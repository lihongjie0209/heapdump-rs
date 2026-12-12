import java.lang.reflect.Method;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.util.HexFormat;

/** Development-only: invoke the frozen generator's real payload method, not main/load. */
public final class H2PayloadOracle {
    public static void main(String[] args) throws Exception {
        long row = args.length == 0 ? 42 : Long.parseLong(args[0]);
        Class<?> generator = Class.forName("H2LargeLoad", false, H2PayloadOracle.class.getClassLoader());
        Method method = generator.getDeclaredMethod("payload", long.class);
        method.setAccessible(true);
        String value = (String) method.invoke(null, row);
        if (value.length() != 4096 || !value.chars().allMatch(c -> c >= 32 && c < 127)) {
            throw new IllegalStateException("generator payload does not meet frozen ASCII contract");
        }
        byte[] bytes = value.getBytes(StandardCharsets.US_ASCII);
        String sha = HexFormat.of().formatHex(MessageDigest.getInstance("SHA-256").digest(bytes));
        System.out.println("{\"row\":" + row + ",\"bytes\":" + bytes.length + ",\"sha256\":\"" + sha + "\"}");
    }
}
