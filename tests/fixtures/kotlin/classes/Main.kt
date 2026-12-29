const val LIMIT = 10
val names = listOf("a", "b")
var count = 0
    private set

class Counter(start: Int, val step: Int = 1) {
    var value = start
        private set
    var limit = 100
        set(value) {
            require(value >= 0) { "bad $value" }
            field = value
        }
    val left: Int
        get() = limit - value
    val words by lazy { "value $value" }
    lateinit var note: String

    constructor(text: String) : this(text.toInt())

    fun next(): Int {
        value += step
        return value
    }
}

enum class Op(val sign: Char) {
    PLUS('+') {
        override fun apply(a: Int, b: Int) = a + b
    },
    MINUS('-') {
        override fun apply(a: Int, b: Int) = a - b
    };

    abstract fun apply(a: Int, b: Int): Int

    companion object {
        fun of(c: Char): Op? = entries.find { it.sign == c }
    }
}

object Registry {
    private val all = mutableMapOf<String, Int>()

    fun add(name: String, n: Int) {
        all[name] = n
    }
}

interface Greeter {
    fun greet(name: String): String
}

object Polite : Greeter {
    override fun greet(name: String): String = "Dear $name"
}

class Named private constructor(val name: String) {
    companion object Factory : Greeter {
        override fun greet(name: String): String = Named(name).name
    }
}

fun interface Scorer {
    fun score(name: String): Int
}

@JvmInline
value class Meters(val v: Double) {
    fun km(): Double = v / 1000
}

abstract class Repo<K : Comparable<K>, V : Any> {
    protected val items: MutableMap<K, V> = mutableMapOf()

    open fun put(key: K, value: V) {
        items[key] = value
    }

    fun find(key: K): V? = items[key]
}

class Names : Repo<String, Int>() {
    override fun put(key: String, value: Int) = super.put(key.lowercase(), value)
}

class Outer(val name: String) {
    var seen = 0

    inner class Row(val n: Int) {
        fun text(): String = "$name $n"
    }

    class Apart(val n: Int)
}

fun greet(greeter: Greeter): String = greeter.greet("x")

fun main() {
    val counter = Counter("3")
    counter.limit = 5
    counter.note = "n"
    count += counter.next() + counter.left
    println(counter.words + counter.note + count + LIMIT + names)
    println(Op.of('+')?.apply(1, 2))
    Registry.add("a", 1)
    println(greet(Polite) + greet(Named))
    println(Scorer { it.length }.score("abc"))
    println(Meters(1500.0).km())
    println(Names().apply { put("A", 1) }.find("a"))
    val outer = Outer("o")
    outer.seen++
    println(outer.Row(1).text() + Outer.Apart(2).n)
    var runs = 0
    val runner = object : Runnable {
        override fun run() {
            runs++
        }
    }
    runner.run()
    println(runs)
}
