import java.util.HashMap;
import java.util.Map;

class Plain {
    final int n;

    Plain(int n) {
        this.n = n;
    }
}

class Keep<K> {
    final Map<K, Integer> all = new HashMap<>();

    void put(K key) {
        all.put(key, 1);
    }
}

public class Main {
    public static void main(String[] args) {
        Keep<Plain> keep = new Keep<>();
        keep.put(new Plain(1));
        keep.put(new Plain(1));
        System.out.println(keep.all.size());
    }
}
