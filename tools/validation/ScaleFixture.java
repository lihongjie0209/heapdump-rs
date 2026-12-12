import com.sun.management.HotSpotDiagnosticMXBean;
import java.lang.management.ManagementFactory;
public final class ScaleFixture {
    static final class Node {
        long number;
        Node next, shared;
        Object payload;
        Node(long n) { number=n; }
    }
    static Node[] ROOT;
    static Object[] PRIMITIVES;
    public static void main(String[] args) throws Exception {
        int n=Integer.parseInt(args[0]);
        ROOT=new Node[n];
        for(int i=0;i<n;i++) ROOT[i]=new Node(i==0?Long.MAX_VALUE:i==1?Long.MIN_VALUE:i);
        for(int i=0;i<n;i++) {
            ROOT[i].next=ROOT[(i+1)%n];
            ROOT[i].shared=ROOT[i%17];
            if(i%64==0) ROOT[i].payload=new long[]{Long.MIN_VALUE,9007199254740993L,Long.MAX_VALUE,i};
        }
        PRIMITIVES=new Object[]{new byte[]{-128,-1,0,127},new short[]{-32768,32767},
            new int[]{Integer.MIN_VALUE,Integer.MAX_VALUE},new long[]{Long.MIN_VALUE,9007199254740993L,Long.MAX_VALUE},
            new char[]{0,'中'},new boolean[]{true,false},new float[]{Float.NaN,Float.POSITIVE_INFINITY},
            new double[]{Double.NEGATIVE_INFINITY,-0.0,Math.PI},"validation-中文-🦀"};
        ManagementFactory.getPlatformMXBean(HotSpotDiagnosticMXBean.class).dumpHeap(args[1],false);
        System.out.println("nodes="+n+" fieldsPerNode=4 expectedNullPayload="+(n-(n+63)/64));
    }
}
