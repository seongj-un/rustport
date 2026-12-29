var total: Int = 0
const val LIMIT = 10
val NAMES: List<String> = listOf("a")
val PARSED: Int = "12".toInt()

class Counter {
    var n: Int = 0

    fun next(): Int {
        n++
        return n
    }

    fun twice(): Int {
        next()
        return next()
    }

    fun seen(): Int = n
}

class Bag {
    val all: MutableList<String> = mutableListOf()

    fun add(one: String) {
        all.add(one)
    }
}

class Built(name: String) {
    val name: String
    val size: Int

    init {
        this.name = name.trim()
        size = name.length
    }
}

class Leaking {
    val name: String

    init {
        ALL.add(this)
        name = "x".trim()
    }

    companion object {
        val ALL: MutableList<Leaking> = mutableListOf()
    }
}

class InSet(val n: Int)

class Compared(val n: Int)

class Plain(val n: Int)

enum class Level(val weight: Int) {
    LOW(1),
    HIGH(5),
}

abstract class Shape {
    abstract fun area(): Double
}

class Square(val side: Double) : Shape() {
    override fun area(): Double = side * side
}

class List2 {
    var size: Int = 0

    inner class Walk {
        var at: Int = 0

        fun more(): Boolean = at < size

        fun step() {
            at++
        }
    }

    fun walk(): Walk = Walk()

    fun grow() {
        size++
    }
}

fun add(n: Int) {
    total += n
}

fun main(args: Array<String>) {
    val counter = Counter()
    println(counter.twice() + counter.seen())
    Bag().add("x")
    println(Built("a").name)
    Leaking()
    val set = HashSet<InSet>()
    set.add(InSet(1))
    println(set.size)
    println(Compared(1) === Compared(1))
    println(Plain(1).n)
    println(Level.HIGH.weight)
    val shape: Shape = Square(2.0)
    println(shape.area())
    val list = List2()
    list.grow()
    val walk = list.walk()
    while (walk.more()) walk.step()
    add(LIMIT + PARSED)
    println("$total${NAMES[0]}")
}
