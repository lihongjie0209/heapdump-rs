import com.sun.management.HotSpotDiagnosticMXBean;
import java.lang.management.ManagementFactory;
import java.lang.ref.WeakReference;
public final class DumpFixture {
    static final class Parent { int inherited = 42; Object shared; }
    static final class Node { long number; Node next; Object payload; Node(long n) { number=n; } }
    static final Object[] ROOT;
    static {
        Node a=new Node(Long.MAX_VALUE); Node b=new Node(Long.MIN_VALUE);
        a.next=b; b.next=a;
        a.payload="heap-中文-🦀"; b.payload=new long[]{Long.MIN_VALUE,0,Long.MAX_VALUE};
        ROOT=new Object[]{a,b,a,null,new byte[]{-128,-1,0,127},new int[]{1,-1,Integer.MAX_VALUE},
            new char[]{0,65,'中'},new boolean[]{true,false},new float[]{Float.NaN,Float.POSITIVE_INFINITY},
            new double[]{Double.NEGATIVE_INFINITY,-0.0,Math.PI},new short[]{Short.MIN_VALUE,Short.MAX_VALUE},new WeakReference<>(new Node(17))};
    }
    public static void main(String[] args) throws Exception {
        ManagementFactory.getPlatformMXBean(HotSpotDiagnosticMXBean.class).dumpHeap(args[0], false);
        System.out.println("dumped nodes="+ROOT.length);
    }
}
