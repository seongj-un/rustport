class Bare {
    val n: Int = 1
}

class Keyed(val n: Int) {
    override fun equals(other: Any?): Boolean = other is Keyed && other.n == n

    override fun hashCode(): Int = n

    override fun toString(): String = "k$n"
}

enum class Color { RED, BLUE }

fun bare() {
    println(Bare())
}

fun keyed() {
    println(Keyed(1))
}

fun hashed(bare: Bare) {
    println(bare.hashCode())
}

fun walked(all: Set<Bare>) {
    for (each in all) println(each.n)
}

fun walkedKeys(all: Set<Keyed>) {
    for (each in all) println(each.n)
}

fun colors(all: Map<Color, Int>) {
    for (each in all.keys) println(each)
}

fun words(all: Set<String>) {
    for (each in all) println(each)
}

fun fixed() {
    for (each in java.util.Set.of("a", "b")) println(each)
}

fun now(): Long = System.currentTimeMillis()

fun thread() {
    Thread { println("x") }.start()
}

fun half(text: String) {
    println("${text[0]}")
}

fun main(args: Array<String>) {
    bare()
    keyed()
    hashed(Bare())
    walked(HashSet(listOf(Bare())))
    walkedKeys(HashSet(listOf(Keyed(1))))
    colors(HashMap(java.util.Map.of(Color.RED, 1)))
    words(HashSet(listOf("a")))
    fixed()
    println(now())
    thread()
    half("a")
}
