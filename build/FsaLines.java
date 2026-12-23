/** Prints every entry of a morfologik dictionary as stored, frequency byte included. */
public class FsaLines {
    public static void main(String[] args) throws Exception {
        var fsa = morfologik.fsa.FSA.read(java.nio.file.Files.newInputStream(java.nio.file.Path.of(args[0])));
        var out = new java.io.BufferedOutputStream(System.out);
        for (java.nio.ByteBuffer entry : fsa) {
            out.write(entry.array(), entry.position(), entry.remaining());
            out.write('\n');
        }
        out.flush();
    }
}
