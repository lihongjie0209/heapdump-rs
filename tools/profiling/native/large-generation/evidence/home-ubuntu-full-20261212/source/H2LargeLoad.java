import com.sun.management.HotSpotDiagnosticMXBean;
import java.io.IOException;
import java.lang.management.ManagementFactory;
import java.math.BigInteger;
import java.nio.charset.StandardCharsets;
import java.nio.file.*;
import java.sql.*;
import java.time.Instant;
import java.util.*;

/** Development workload: real H2 in-memory rows and indexes, deterministic test data. */
public final class H2LargeLoad {
    static final int PAYLOAD_CHARS = 4096;
    static final int BATCH = 512;
    static final long SEED = 0x5eed20261212L;
    static final String ALPHABET = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    static final String URL = "jdbc:h2:mem:heapbench;DB_CLOSE_DELAY=-1";
    static final String SCHEMA = "CREATE TABLE BENCH_ORDERS (ID BIGINT PRIMARY KEY, CUSTOMER_ID BIGINT NOT NULL, STATUS VARCHAR(8) NOT NULL, DISPLAY_NAME VARCHAR(64) NOT NULL, AMOUNT BIGINT NOT NULL, CREATED_MILLIS BIGINT NOT NULL, PAYLOAD VARCHAR(4096))";
    static final String INDEX = "CREATE INDEX ORDERS_CUSTOMER_STATUS ON BENCH_ORDERS(CUSTOMER_ID, STATUS)";
    static final String[] STATUS = {"NEW", "PAID", "SHIPPED", "DONE"};
    // Retain only a JDBC connection; the loader never keeps an application-side row collection.
    static Connection keeper;

    static long mix64(long z) {
        z = (z ^ (z >>> 30)) * 0xbf58476d1ce4e5b9L;
        z = (z ^ (z >>> 27)) * 0x94d049bb133111ebL;
        return z ^ (z >>> 31);
    }
    static String payload(long row) {
        char[] chars = new char[PAYLOAD_CHARS];
        chars[0] = 'p';
        for (int i = 0; i < 16; i++) {
            chars[i + 1] = Character.forDigit((int) ((row >>> ((15 - i) * 4)) & 15), 16);
        }
        long state = SEED ^ row;
        int at = 17;
        while (at < chars.length) {
            state += 0x9e3779b97f4a7c15L;
            long word = mix64(state);
            for (int i = 0; i < 10 && at < chars.length; i++) {
                chars[at++] = ALPHABET.charAt((int) (word & 63));
                word >>>= 6;
            }
        }
        return new String(chars);
    }
    static long nullCount(long rows) { return (rows + 63) / 64; }
    static BigInteger amountSum(long rows) {
        return BigInteger.valueOf(rows).multiply(BigInteger.valueOf(rows - 1))
            .divide(BigInteger.TWO).subtract(BigInteger.TWO);
    }
    static void require(boolean valid, String message) {
        if (!valid) throw new IllegalStateException(message);
    }
    static void selfTest() {
        String one = payload(42);
        require(one.length() == 4096, "payload length");
        require(one.equals(payload(42)), "deterministic payload");
        require(!one.equals(payload(43)), "unique row prefix");
        require(one.chars().allMatch(c -> c >= 32 && c < 127), "ASCII payload");
        require(nullCount(64) == 1 && nullCount(65) == 2 && nullCount(50_000) == 782, "null count");
        require(amountSum(2).equals(BigInteger.valueOf(-1)) && amountSum(3).equals(BigInteger.ONE), "exact sum");
        System.out.println("H2LargeLoad self-test passed");
    }
    static void load(long rows) throws SQLException {
        try (Statement statement = keeper.createStatement()) {
            statement.execute(SCHEMA);
            statement.execute(INDEX);
        }
        keeper.setAutoCommit(false);
        try (PreparedStatement insert = keeper.prepareStatement("INSERT INTO BENCH_ORDERS VALUES(?,?,?,?,?,?,?)")) {
            int pending = 0;
            for (long i = 0; i < rows; i++) {
                insert.setLong(1, i);
                insert.setLong(2, i % 100_000);
                insert.setString(3, STATUS[(int) (i & 3)]);
                insert.setString(4, "customer-" + i);
                insert.setLong(5, i == 0 ? Long.MAX_VALUE : i == 1 ? Long.MIN_VALUE : i);
                insert.setLong(6, 1_700_000_000_000L + i);
                if ((i & 63) == 0) insert.setNull(7, Types.VARCHAR);
                else insert.setString(7, payload(i));
                insert.addBatch();
                if (++pending == BATCH) {
                    verifyBatch(insert.executeBatch());
                    insert.clearBatch();
                    keeper.commit();
                    pending = 0;
                }
                if ((i + 1) % 50_000 == 0) System.err.println("loaded_rows=" + (i + 1));
            }
            if (pending != 0) verifyBatch(insert.executeBatch());
            keeper.commit();
        }
        keeper.setAutoCommit(true);
    }
    static void verifyBatch(int[] updates) {
        for (int n : updates) require(n == 1 || n == Statement.SUCCESS_NO_INFO, "unexpected insert update count");
    }
    static Map<String, Object> validateSql(long rows) throws SQLException {
        String sql = "SELECT COUNT(*),MIN(ID),MAX(ID),SUM(CASE WHEN PAYLOAD IS NULL THEN 1 ELSE 0 END),SUM(COALESCE(CHAR_LENGTH(PAYLOAD),0)),MIN(AMOUNT),MAX(AMOUNT),SUM(AMOUNT) FROM BENCH_ORDERS";
        Map<String, Object> result = new LinkedHashMap<>();
        try (Statement statement = keeper.createStatement(); ResultSet r = statement.executeQuery(sql)) {
            require(r.next(), "SQL aggregate missing");
            require(r.getLong(1) == rows && r.getLong(2) == 0 && r.getLong(3) == rows - 1, "row/id oracle mismatch");
            require(r.getLong(4) == nullCount(rows), "NULL oracle mismatch");
            long characters = Math.multiplyExact(rows - nullCount(rows), PAYLOAD_CHARS);
            require(r.getLong(5) == characters, "payload character oracle mismatch");
            require(r.getLong(6) == Long.MIN_VALUE && r.getLong(7) == Long.MAX_VALUE, "long extrema mismatch");
            require(r.getBigDecimal(8).toBigIntegerExact().equals(amountSum(rows)), "exact long sum mismatch");
            result.put("row_count", rows);
            result.put("min_id", 0);
            result.put("max_id", rows - 1);
            result.put("null_payload_rows", nullCount(rows));
            result.put("payload_ascii_characters", characters);
            result.put("min_amount", Long.toString(r.getLong(6)));
            result.put("max_amount", Long.toString(r.getLong(7)));
            result.put("sum_amount", r.getBigDecimal(8).toPlainString());
            result.put("verification_sql", sql);
            require(!r.next(), "duplicate SQL aggregate");
        }
        return result;
    }
    static String json(Object value) {
        if (value == null) return "null";
        if (value instanceof Number || value instanceof Boolean) return value.toString();
        if (value instanceof Map<?, ?> map) {
            List<String> pairs = new ArrayList<>();
            map.forEach((key, item) -> pairs.add(json(key.toString()) + ":" + json(item)));
            return "{" + String.join(",", pairs) + "}";
        }
        if (value instanceof Collection<?> items) {
            List<String> parts = new ArrayList<>();
            for (Object item : items) parts.add(json(item));
            return "[" + String.join(",", parts) + "]";
        }
        StringBuilder out = new StringBuilder("\"");
        for (char c : value.toString().toCharArray()) {
            if (c == '"' || c == '\\') out.append('\\').append(c);
            else if (c < 32) out.append(String.format(Locale.ROOT, "\\u%04x", (int) c));
            else out.append(c);
        }
        return out.append('"').toString();
    }
    static void writeJson(Path path, Map<String, Object> facts) throws IOException {
        Path temporary = path.resolveSibling(path.getFileName() + ".tmp");
        Files.writeString(temporary, json(facts) + "\n", StandardCharsets.UTF_8);
        Files.move(temporary, path, StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING);
    }
    static Map<String, Object> processMemory() throws IOException {
        Map<String, Object> values = new LinkedHashMap<>();
        for (String line : Files.readAllLines(Path.of("/proc/self/status"))) {
            if (line.startsWith("VmRSS:") || line.startsWith("VmHWM:")) {
                String[] parts = line.trim().split("\\s+");
                values.put(parts[0].replace(":", "") + "_KiB", Long.parseLong(parts[1]));
            }
        }
        values.put("heap_used_bytes", Runtime.getRuntime().totalMemory() - Runtime.getRuntime().freeMemory());
        values.put("heap_committed_bytes", Runtime.getRuntime().totalMemory());
        values.put("heap_max_bytes", Runtime.getRuntime().maxMemory());
        return values;
    }
    public static void main(String[] args) throws Exception {
        if (args.length == 1 && args[0].equals("--self-test")) { selfTest(); return; }
        if (args.length != 2) throw new IllegalArgumentException("usage: H2LargeLoad ROWS NEW_RUN_DIRECTORY");
        long rows = Long.parseLong(args[0]);
        if (rows < 2 || rows > 5_000_000) throw new IllegalArgumentException("rows outside supported workload bound");
        Path directory = Path.of(args[1]).toAbsolutePath();
        Files.createDirectories(directory);
        Path dump = directory.resolve("heap.hprof");
        if (Files.exists(dump) || Files.exists(directory.resolve("capture.json"))) throw new IOException("refuse existing capture");
        Class.forName("org.h2.Driver");
        keeper = DriverManager.getConnection(URL, "sa", "");
        require(keeper.getMetaData().getDatabaseProductVersion().startsWith("2.3.232"), "wrong H2 version");
        Map<String, Object> facts = new LinkedHashMap<>();
        facts.put("label", "controlled mature H2 application workload; generated data; not production");
        facts.put("started_utc", Instant.now().toString());
        facts.put("pid", ProcessHandle.current().pid());
        facts.put("h2_version", keeper.getMetaData().getDatabaseProductVersion());
        facts.put("java_runtime_version", System.getProperty("java.runtime.version"));
        facts.put("java_vm", System.getProperty("java.vm.name"));
        facts.put("jvm_input_arguments", ManagementFactory.getRuntimeMXBean().getInputArguments());
        facts.put("rows", rows);
        facts.put("payload_characters", PAYLOAD_CHARS);
        facts.put("seed_hex", Long.toHexString(SEED));
        facts.put("batch_rows", BATCH);
        facts.put("jdbc_url", URL);
        facts.put("schema_sql", SCHEMA);
        facts.put("secondary_index_sql", INDEX);
        long start = System.nanoTime();
        load(rows); // Return before capture, removing loader-local payload and batch references.
        facts.put("load_seconds", (System.nanoTime() - start) / 1e9);
        facts.put("sql_oracle", validateSql(rows));
        facts.put("capture_phase", "all batches committed; loader returned; statements closed; SQL oracle passed; connection retained");
        facts.put("phase_ready_utc", Instant.now().toString());
        facts.put("before_dump_memory", processMemory());
        facts.put("capture_api", "HotSpotDiagnosticMXBean.dumpHeap");
        facts.put("live", true);
        writeJson(directory.resolve("ready.json"), facts);
        System.err.println("phase_ready_after_commit_sql_oracle");
        HotSpotDiagnosticMXBean bean = ManagementFactory.getPlatformMXBean(HotSpotDiagnosticMXBean.class);
        start = System.nanoTime();
        bean.dumpHeap(dump.toString(), true);
        facts.put("dump_seconds", (System.nanoTime() - start) / 1e9);
        facts.put("dump_bytes", Files.size(dump));
        facts.put("after_dump_memory", processMemory());
        facts.put("completed_utc", Instant.now().toString());
        writeJson(directory.resolve("capture.json"), facts);
        System.out.println(json(facts));
        try (Statement statement = keeper.createStatement()) { statement.execute("SHUTDOWN"); }
        keeper.close();
    }
}
