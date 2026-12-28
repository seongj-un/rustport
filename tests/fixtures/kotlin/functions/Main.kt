import java.io.File

fun shout(text: String, times: Int = 1, vararg more: String): String = text.uppercase() + "!".repeat(times) + more.size

fun String.twice(): String = this + this

fun String?.orDash(): String = this ?: "-"

val String.initial: Char
    get() = this[0]

fun <T : Comparable<T>> biggest(all: List<T>): T = all.max()

inline fun <T, R> T.pipe(f: (T) -> R): R = f(this)

fun each(all: List<Int>, act: (Int) -> Unit) = all.forEach(act)

fun fail(why: String): Nothing = throw IllegalStateException(why)

fun kind(any: Any?): String = when (any) {
    null -> "null"
    0, 1 -> "small"
    is Int -> if (any in 2..9) "digit" else "int"
    is String -> "s${any.length}"
    is List<*> -> "list of ${any.size}"
    else -> fail("what is it")
}

fun needed(text: String?): Int = text!!.length

fun wanted(text: String?): Int = requireNotNull(text) { "no text" }.length

fun cast(any: Any): Int = any as Int

fun tried(any: Any): Int? = any as? Int

fun picked(all: List<Int>): Int = all.first { it > 3 }

fun guarded(text: String): Int = try {
    text.toInt()
} catch (e: NumberFormatException) {
    -1
} finally {
    println("read")
}

fun read(path: String): List<String> = File(path).bufferedReader().use { it.readLines() }

fun missing(path: String): Int = try {
    read(path).size
} catch (e: java.io.IOException) {
    0
}

fun checked(n: Int): Int {
    require(n > 0) { "n is $n" }
    check(n < 100)
    return n
}

fun parsed(text: String): Result<Int> = runCatching { text.toInt() }

fun main() {
    println(shout("a", more = arrayOf("b")) + "ab".twice() + null.orDash() + "x".initial)
    println(biggest(listOf(1, 2)).pipe { it + 1 })
    each(listOf(1)) { println(it) }
    println(kind(3) + needed("a") + wanted("b") + cast(1) + tried("x") + picked(listOf(4)))
    println(guarded("x") + missing("nowhere") + checked(1))
    println(parsed("1").getOrNull())
}
