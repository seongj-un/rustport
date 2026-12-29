class Plain(val n: Int)

class Keep<K> {
    val all: MutableMap<K, Int> = HashMap()

    fun put(key: K) {
        all.put(key, 1)
    }
}

fun main(args: Array<String>) {
    val keep = Keep<Plain>()
    keep.put(Plain(1))
    keep.put(Plain(1))
    println(keep.all.size)
}
