import java.util.function.IntUnaryOperator

class Bad(message: String) : RuntimeException(message)

interface Step {
    fun run(x: Int): Int
}

class Failing : Step {
    override fun run(x: Int): Int = throw Bad("no $x")
}

class Row(val rank: Int) : Comparable<Row> {
    override fun compareTo(other: Row): Int {
        if (other.rank < 0) throw Bad("rank")
        return rank.compareTo(other.rank)
    }

    override fun toString(): String {
        if (rank == 7) throw IllegalStateException()
        return "row $rank"
    }
}

fun unnoticed(all: IntArray, i: Int): Int = all[i]

fun noticed(all: IntArray, i: Int): Int = all[i]

fun catching(all: IntArray, i: Int): Int =
    try {
        noticed(all, i)
    } catch (e: IndexOutOfBoundsException) {
        -1
    }

fun under(a: Int, b: Int): Int = a / b

fun cleaning() {
    try {
        under(1, 2)
    } finally {
        println("done")
    }
}

fun divided(a: Int): Int = a / 2 + a % 3

fun parsed(text: String): Int =
    try {
        text.toInt()
    } catch (e: NumberFormatException) {
        throw Bad("bad $text")
    }

fun applied(f: IntUnaryOperator, x: Int): Int = f.applyAsInt(x)

fun stepped(step: Step, x: Int): Int = step.run(x)

fun rethrown(text: String) {
    try {
        parsed(text)
    } catch (e: Bad) {
        throw e
    }
}

fun swallowed() {
    try {
        throw IllegalStateException()
    } catch (e: RuntimeException) {
        println(e.message)
    }
}

fun ordered(rows: MutableList<Row>) {
    rows.sort()
}

fun shown(row: Row) {
    println("row: $row")
}

fun asText(any: Any): String = any as String

fun removing(all: MutableList<Int>) {
    for (each in all) if (each == 3) all.remove(each)
}

fun at(all: List<String>, i: Int): String = all[i]

fun down(n: Int): Int {
    if (n == 0) throw Bad("zero")
    return down(n - 1)
}

fun main(args: Array<String>) {
    val all = intArrayOf(1)
    println(unnoticed(all, 0) + catching(all, 0) + divided(3))
    cleaning()
    println(stepped(Failing(), 1) + applied({ x -> parsed("1") + x }, 1))
    rethrown("1")
    swallowed()
    ordered(mutableListOf())
    shown(Row(1))
    println(asText("x") + at(listOf("a"), 0) + down(3))
    removing(mutableListOf(3))
}
