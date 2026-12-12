# Parser reference sources

All original source checkouts are ignored under references/. The Rust implementation is independently written from format structure and observed tests; no GPL/EPL implementation was copied into Rust. Development reference Java classes are not linked into or shipped with the Rust binary.

| Project | URL | Exact commit read | License | Files consulted |
| --- | --- | --- | --- | --- |
| Eclipse MAT | https://github.com/eclipse-mat/mat | 61b76295aecbb137dbdd4d635c5b3f8c43db8274 | EPL-2.0; see upstream LICENSE | plugins/org.eclipse.mat.hprof/src/org/eclipse/mat/hprof/Pass1Parser.java, HprofParserHandlerImpl.java, AbstractParser.java, Constants.java |
| VisualVM heap library | https://github.com/oracle/visualvm | 23545176ebd851e400beaeafbd328b019d9649d1 | GPL-2.0 with Classpath exception; see upstream LICENSE.txt and per-file headers | visualvm/libs.profiler/lib.profiler.heap/src/org/graalvm/visualvm/lib/jfluid/heap/{HprofHeap,HeapFactory,ClassDump,HprofByteBuffer}.java |

MAT was used for root record/layout interpretation and checked against actual record lengths. VisualVM was additionally compiled as a standalone development reference library with javac. tools/parser/VisualVmReference.java is an original adapter calling its public Heap/JavaClass/Instance interfaces; it outputs class and fixture-object summaries. The Rust reference_summary example emits comparable summaries; tools/parser/validate_java.sh checks both outputs.

Reading/compiling the reference library is distinct from distributing it. The validation script needs a user/developer-provided upstream checkout and JDK only during testing. The released runtime needs neither Java nor these checkouts. The executed differential scope covers class count, non-class instance count and selected fixture instance IDs/counts/long values; full reference-graph equivalence, all object layouts and MAT retained-size parity are not yet established.
