import java.io.File;
import java.util.*;
import org.graalvm.visualvm.lib.jfluid.heap.*;
/** Independent test adapter over the unmodified upstream VisualVM heap library. */
public final class VisualVmReference {
    static String quote(String s) { return "\""+s.replace("\\","\\\\").replace("\"","\\\"").replace("\n","\\n").replace("\r","\\r").replace("\t","\\t")+"\""; }
    public static void main(String[] args) throws Exception {
        Heap heap=HeapFactory.createHeap(new File(args[0]));
        long total=0; Iterator<Instance> iterator=heap.getAllInstancesIterator();while(iterator.hasNext()){iterator.next();total++;}
        System.out.println("{\"classes\":"+heap.getAllClasses().size()+",\"objects\":"+total+",\"fixture_classes\":[");
        boolean first=true;
        for(JavaClass c:heap.getAllClasses()) {
            if(!c.getName().startsWith("DumpFixture"))continue;
            if(!first)System.out.println(",");first=false;
            System.out.print("{\"name\":"+quote(c.getName())+",\"count\":"+c.getInstancesCount()+",\"instances\":[");
            boolean f=true;
            for(Instance i:c.getInstances()) {
                if(!f)System.out.print(",");f=false;
                Object number=i.getValueOfField("number");
                System.out.print("{\"id\":"+quote(Long.toUnsignedString(i.getInstanceId()))+",\"number\":"+(number==null?"null":quote(number.toString()))+"}");
            }
            System.out.print("]}");
        }
        System.out.println("]}");
    }
}
