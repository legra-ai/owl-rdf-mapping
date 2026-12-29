//! How the triples of an index use the properties that they do not declare.
use hashbrown::{HashMap, HashSet};
use iri_rfc3987::Iri;
use owl_structural_model::{DeclarationFacts, EntityKind, EntityKinds, PropertyUse};
use rdf_structural_model::{Subject, Term};

use super::index::MemoryQuadIndex;
use super::interner::TermId;
use super::terms::CompactKey;
use crate::encode::{OWL, RDF, RDFS, iri_ref, term_ref};
use crate::index::{EdgeClass, PhaseRank};

/// The use of one property without a declaration in the document.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct UndeclaredUse {
    /// The statements with the property as their predicate.
    pub(crate) statements: u64,
    pub(crate) usage: PropertyUse,
    /// Its type implies its declaration (Mapping Table 6).
    declared: bool,
}

/// What a triple with some predicate tells of a property.
#[derive(Debug, Clone, Copy)]
enum Role {
    /// Nothing.
    None,
    /// The predicate itself is a property without a declaration.
    Undeclared,
    /// The subject, the object or both are properties in the logic.
    InLogic { subject: bool, object: bool },
    /// The object is a list of properties, and so may the subject be one.
    List { subject: bool },
    /// The object is a list, of properties if the subject says so.
    Members,
    /// The object is the type of the subject.
    Type,
}

impl Role {
    /// The predicates whose subject or object is a property in the logic.
    const IN_LOGIC: [(&str, &str, bool, bool); 8] = [
        (OWL, "onProperty", false, true),
        (OWL, "assertionProperty", false, true),
        (OWL, "inverseOf", true, true),
        (OWL, "equivalentProperty", true, true),
        (OWL, "propertyDisjointWith", true, true),
        (RDFS, "subPropertyOf", true, true),
        (RDFS, "domain", true, false),
        (RDFS, "range", true, false),
    ];

    fn of(predicate: &Iri<String>, declared: &DeclarationFacts) -> Self {
        let text = predicate.as_str();
        let Some((namespace, local)) = [RDF, RDFS, OWL]
            .into_iter()
            .find_map(|namespace| Some((namespace, text.strip_prefix(namespace)?)))
        else {
            return if declared.kinds_of(predicate).any_property() {
                Self::None
            } else {
                Self::Undeclared
            };
        };
        match (namespace, local) {
            (RDF, "type") => return Self::Type,
            (OWL, "propertyChainAxiom") => return Self::List { subject: true },
            (OWL, "hasKey" | "onProperties") => return Self::List { subject: false },
            (OWL, "members") => return Self::Members,
            _ => {}
        }
        Self::IN_LOGIC
            .into_iter()
            .find(|(ns, name, ..)| (*ns, *name) == (namespace, local))
            .map_or(Self::None, |(_, _, subject, object)| Self::InLogic {
                subject,
                object,
            })
    }
}

/// Questions about the declared kinds of one IRI.
pub(crate) trait KindsOfProperty {
    /// Whether it is declared as a property of any kind.
    fn any_property(self) -> bool;

    /// Whether a statement about it describes a class, a datatype or a
    /// property, and no individual.
    fn described_by_annotations(self) -> bool;
}

impl KindsOfProperty for EntityKinds {
    fn any_property(self) -> bool {
        self.contains(EntityKind::ObjectProperty)
            || self.contains(EntityKind::DataProperty)
            || self.contains(EntityKind::AnnotationProperty)
    }

    fn described_by_annotations(self) -> bool {
        !self.is_empty() && !self.contains(EntityKind::NamedIndividual)
    }
}

impl MemoryQuadIndex {
    /// Whether a triple has the predicate `iri`.
    pub(crate) fn has_predicate(&self, iri: &Iri<String>) -> bool {
        self.terms().predicate(iri).is_some()
    }

    /// How the triples use the properties that `declared`, the declarations of
    /// the same document, does not have. The whole index is read once.
    // bounded: one entry per such property of one document whose index is in
    // memory.
    pub(crate) fn undeclared_uses<'a>(
        &'a self,
        declared: &DeclarationFacts,
    ) -> HashMap<&'a Iri<String>, UndeclaredUse> {
        let mut scan = Scan::new(self, declared);
        for key in self.keys() {
            // The others are backlinks, which repeat a triple.
            if key.class != EdgeClass::AnnotatedBy {
                scan.visit(key);
            }
        }
        scan.read_lists();
        scan.uses.retain(|_, found| !found.declared);
        scan.uses
    }
}

/// One pass over the keys of an index.
struct Scan<'a, 'd> {
    index: &'a MemoryQuadIndex,
    declared: &'d DeclarationFacts,
    /// By the id of the predicate.
    roles: Vec<Role>,
    /// The types that put a property in the logic, and the one that implies
    /// the declaration of an annotation property.
    characteristics: Vec<TermId>,
    ontology_property: Option<TermId>,
    disjoint_properties: Option<TermId>,
    /// The nodes typed `owl:Ontology`: one, in a usable document.
    headers: Vec<TermId>,
    /// The latest subject, and whether statements about it are evidence.
    subject: (TermId, bool),
    /// The latest node that says that its members are disjoint properties.
    disjoint: TermId,
    /// The nodes of lists of properties, by graph, that are still to be read.
    // bounded: one entry per such list of one document whose index is in memory.
    lists: Vec<(TermId, TermId)>,
    uses: HashMap<&'a Iri<String>, UndeclaredUse>,
}

impl<'a, 'd> Scan<'a, 'd> {
    const CHARACTERISTICS: [&'static str; 7] = [
        "FunctionalProperty",
        "InverseFunctionalProperty",
        "ReflexiveProperty",
        "IrreflexiveProperty",
        "SymmetricProperty",
        "AsymmetricProperty",
        "TransitiveProperty",
    ];

    fn new(index: &'a MemoryQuadIndex, declared: &'d DeclarationFacts) -> Self {
        let terms = index.terms();
        let class = |name| terms.object(term_ref(OWL, name));
        Self {
            index,
            declared,
            roles: terms
                .predicates()
                .iter()
                .map(|predicate| Role::of(predicate, declared))
                .collect(),
            characteristics: Self::CHARACTERISTICS
                .into_iter()
                .filter_map(class)
                .collect(),
            ontology_property: class("OntologyProperty"),
            disjoint_properties: class("AllDisjointProperties"),
            headers: Vec::new(),
            subject: (TermId::NONE, false),
            disjoint: TermId::NONE,
            lists: Vec::new(),
            uses: HashMap::new(),
        }
    }

    fn visit(&mut self, key: &CompactKey) {
        // Headers come first in the order of the keys.
        if key.rank == PhaseRank::Header {
            self.headers.push(key.subject);
            return;
        }
        let terms = self.index.terms();
        match self.roles[key.first.position()] {
            Role::None => {}
            Role::Undeclared => {
                let describes = self.describes(key.subject);
                let found = self.uses.entry(terms.predicate_of(key.first)).or_default();
                found.statements += 1;
                if describes {
                    found.usage = found.usage.annotating();
                }
            }
            Role::InLogic { subject, object } => {
                if subject && let Subject::Iri(property) = terms.subject_of(key.subject) {
                    self.in_logic(property);
                }
                if object && let Term::Iri(property) = terms.object_of(key.second) {
                    self.in_logic(property);
                }
            }
            Role::List { subject } => {
                self.lists.push((key.graph, key.second));
                if subject && let Subject::Iri(property) = terms.subject_of(key.subject) {
                    self.in_logic(property);
                }
            }
            // The types of a node come before its other statements.
            Role::Members => {
                if self.disjoint == key.subject {
                    self.lists.push((key.graph, key.second));
                }
            }
            Role::Type => {
                if self.disjoint_properties == Some(key.second) {
                    self.disjoint = key.subject;
                }
                let Subject::Iri(property) = terms.subject_of(key.subject) else {
                    return;
                };
                if self.characteristics.contains(&key.second) {
                    self.in_logic(property);
                } else if self.ontology_property == Some(key.second) {
                    self.uses.entry(property).or_default().declared = true;
                }
            }
        }
    }

    /// Notes the members of the lists of properties, and of no other list: a
    /// list of individuals may be long.
    fn read_lists(&mut self) {
        let terms = self.index.terms();
        let [first, rest] = ["first", "rest"].map(|name| terms.predicate(iri_ref(RDF, name)));
        // bounded: one entry per node of those lists. A list may return to
        // itself, or share its end with others.
        let mut seen = HashSet::new();
        while let Some((graph, node)) = self.lists.pop() {
            if !seen.insert((graph, node)) {
                continue;
            }
            let Some(subject) = terms.object_as_subject(node) else {
                continue;
            };
            for key in self.index.body_of(graph, subject) {
                if key.class != EdgeClass::Outgoing {
                    continue;
                }
                if Some(key.first) == rest {
                    self.lists.push((graph, key.second));
                } else if Some(key.first) == first
                    && let Term::Iri(property) = terms.object_of(key.second)
                {
                    self.in_logic(property);
                }
            }
        }
    }

    /// Notes `iri` unless the document declares it, as whatever.
    fn in_logic(&mut self, iri: &'a Iri<String>) {
        let kinds = self.declared.kinds_of(iri);
        if kinds.is_empty() || self.index.has_predicate(iri) && !kinds.any_property() {
            let found = self.uses.entry(iri).or_default();
            found.usage = found.usage.in_logic();
        }
    }

    /// Whether `subject` is the ontology, or a class, datatype or property
    /// that the document declares.
    fn describes(&mut self, subject: TermId) -> bool {
        if self.subject.0 != subject {
            let describes = self.headers.contains(&subject)
                || match self.index.terms().subject_of(subject) {
                    Subject::Iri(iri) => self.declared.kinds_of(iri).described_by_annotations(),
                    _ => false,
                };
            self.subject = (subject, describes);
        }
        self.subject.1
    }
}
