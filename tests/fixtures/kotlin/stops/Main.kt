import java.time.LocalDate
import java.util.Date
import kotlin.concurrent.thread
import kotlin.properties.Delegates
import kotlin.random.Random

interface Log {
    fun log(text: String)
}

class Both(log: Log) : Log by log

class Watched {
    var x: Int by Delegates.observable(0) { _, a, b -> println("$a $b") }
}

class Plain(val n: Int)

enum class Color { RED, BLUE, GREEN }

suspend fun later(): Int = 1

fun steps() = sequence {
    yield(1)
}

inline fun <reified T> isOne(any: Any): Boolean = any is T

fun now(): Long = System.currentTimeMillis()

fun day(): String = LocalDate.now().toString()

fun date(): Long = Date().time

fun took(): Long = kotlin.system.measureTimeMillis { println() }

fun dice(): Int = Random.nextInt(6)

fun rolled(): Int = (1..6).random()

fun mixed(all: List<Int>): List<Int> = all.shuffled()

fun started() = thread { println("x") }

fun locked(any: Any): Int = synchronized(any) { 1 }

fun members(): Int = Plain::class.members.size

fun kind(any: Any): String = any.javaClass.name

fun listed() = java.io.File(".").listFiles()

fun ran() = Runtime.getRuntime().exec("ls")

fun shown(plain: Plain): String = "$plain"

fun hashed(plain: Plain): Int = plain.hashCode()

fun shown(all: IntArray) = println(all)

fun ordered(all: Set<Plain>) {
    for (each in HashSet(all)) println(each.n)
}

fun weighed(all: HashMap<Color, Int>) {
    for ((color, weight) in all) println("$color $weight")
}

fun matched(text: String, by: String): Boolean = Regex(by).matches(text)

fun said(format: String, n: Int): String = format.format(n)

fun checked(n: Int) = assert(n > 0)

fun unchecked(all: List<Any>): List<String> = all as List<String>

fun main() {
    println(shown(Plain(1)))
    println(hashed(Plain(2)))
    shown(intArrayOf(1))
    ordered(setOf(Plain(3)))
    weighed(hashMapOf(Color.RED to 1))
}
