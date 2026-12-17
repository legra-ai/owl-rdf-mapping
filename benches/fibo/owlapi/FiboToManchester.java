import java.io.File;
import java.io.IOException;
import java.io.OutputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.stream.Stream;

import org.semanticweb.owlapi.apibinding.OWLManager;
import org.semanticweb.owlapi.formats.ManchesterSyntaxDocumentFormat;
import org.semanticweb.owlapi.io.FileDocumentSource;
import org.semanticweb.owlapi.model.IRI;
import org.semanticweb.owlapi.model.MissingImportHandlingStrategy;
import org.semanticweb.owlapi.model.OWLOntology;
import org.semanticweb.owlapi.model.OWLOntologyIRIMapper;
import org.semanticweb.owlapi.model.OWLOntologyLoaderConfiguration;
import org.semanticweb.owlapi.model.OWLOntologyManager;
import org.semanticweb.owlapi.util.AutoIRIMapper;

/**
 * Convert every RDF/XML document of a FIBO corpus, with its imports closure
 * resolved from the corpus itself, to Manchester syntax with OWLAPI 5.
 *
 * Usage: java -cp 'jars/*:classes' FiboToManchester corpus-dir out-dir
 */
public final class FiboToManchester {
    /** Refuses every IRI the corpus does not hold, so nothing is fetched. */
    private static final OWLOntologyIRIMapper OFFLINE = iri -> IRI.create("file:/nonexistent/offline");

    private FiboToManchester() {}

    public static void main(String[] arguments) throws IOException {
        if (arguments.length != 2) {
            System.err.println("usage: FiboToManchester <corpus-dir> <out-dir>");
            System.exit(2);
        }
        Path corpus = Path.of(arguments[0]).toAbsolutePath();
        Path output = Path.of(arguments[1]).toAbsolutePath();
        long started = System.nanoTime();
        OWLOntologyManager manager = OWLManager.createOWLOntologyManager();
        AutoIRIMapper local = new AutoIRIMapper(corpus.toFile(), true);
        manager.getIRIMappers().set(iri -> {
            IRI document = local.getDocumentIRI(iri);
            return document != null ? document : OFFLINE.getDocumentIRI(iri);
        });
        OWLOntologyLoaderConfiguration configuration = new OWLOntologyLoaderConfiguration()
            .setMissingImportHandlingStrategy(MissingImportHandlingStrategy.SILENT);
        List<Path> documents = new ArrayList<>();
        try (Stream<Path> walk = Files.walk(corpus)) {
            walk.filter(path -> path.toString().endsWith(".rdf")).sorted().forEach(documents::add);
        }
        long mapped = System.nanoTime();
        List<Path> failed = new ArrayList<>();
        List<OWLOntology> loaded = new ArrayList<>();
        List<Path> loadedFrom = new ArrayList<>();
        for (Path document : documents) {
            long one = System.nanoTime();
            OWLOntology imported = byDocument(manager, document);
            if (imported != null) {
                // Loaded already, as an import of an earlier document.
                loaded.add(imported);
                loadedFrom.add(document);
                continue;
            }
            try {
                OWLOntology ontology = manager.loadOntologyFromOntologyDocument(
                    new FileDocumentSource(document.toFile()), configuration);
                loaded.add(ontology);
                loadedFrom.add(document);
                if (System.getenv("FIBO_TRACE") != null) {
                    System.err.printf("%.3f %s%n", (System.nanoTime() - one) / 1e9, document);
                }
            } catch (Exception error) {
                // A document whose ontology IRI was already loaded as an import
                // of an earlier one is the same ontology: render it once.
                OWLOntology existing = alreadyLoaded(manager, error);
                if (existing != null) {
                    loaded.add(existing);
                    loadedFrom.add(document);
                } else {
                    failed.add(document);
                    System.err.println(document + ": " + error);
                }
            }
        }
        long parsed = System.nanoTime();
        long axioms = 0;
        for (int index = 0; index < loaded.size(); index++) {
            OWLOntology ontology = loaded.get(index);
            Path target = output.resolve(corpus.relativize(loadedFrom.get(index)).toString()
                .replaceAll("\\.rdf$", ".omn"));
            Files.createDirectories(target.getParent());
            try (OutputStream stream = Files.newOutputStream(target)) {
                manager.saveOntology(ontology, new ManchesterSyntaxDocumentFormat(), stream);
            } catch (Exception error) {
                failed.add(loadedFrom.get(index));
                System.err.println(target + ": " + error);
            }
            axioms += ontology.getAxiomCount();
        }
        long written = System.nanoTime();
        System.out.printf("documents          %d (%d failed)%n", documents.size(), failed.size());
        System.out.printf("ontologies loaded  %d%n", manager.getOntologies().size());
        System.out.printf("axioms written     %d%n", axioms);
        System.out.printf("map corpus         %.3f s%n", (mapped - started) / 1e9);
        System.out.printf("parse + imports    %.3f s%n", (parsed - mapped) / 1e9);
        System.out.printf("render Manchester  %.3f s%n", (written - parsed) / 1e9);
        System.out.printf("wall time          %.3f s%n", (written - started) / 1e9);
    }

    /** The loaded ontology read from `document`, if any. */
    private static OWLOntology byDocument(OWLOntologyManager manager, Path document) {
        IRI iri = IRI.create(document.toFile());
        return manager.ontologies()
            .filter(ontology -> iri.equals(manager.getOntologyDocumentIRI(ontology)))
            .findAny()
            .orElse(null);
    }

    private static OWLOntology alreadyLoaded(OWLOntologyManager manager, Exception error) {
        if (error instanceof org.semanticweb.owlapi.model.OWLOntologyAlreadyExistsException exists) {
            return manager.getOntology(exists.getOntologyID());
        }
        return null;
    }
}
