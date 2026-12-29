import java.util.function.IntSupplier

val ALL: MutableList<Any> = mutableListOf()

fun next(of: Any): Int {
    ALL.add(of)
    return ALL.size
}

fun Any.kept(): Int = next(this)

inline fun once(run: () -> Unit) {
    run()
}

class LazyUnread(val n: Int) {
    val twice: Int by lazy { n * 2 }
}

class LazyRead(val n: Int) {
    val twice: Int by lazy { n * 2 }
    val more: Int = twice + 1
}

class LazyAlone(val n: Int) {
    val two: Int by lazy { 2 }
    val more: Int = two + n
}

open class LazyAbove(val n: Int) {
    val twice: Int by lazy { n * 2 }
}

class LazyBelow : LazyAbove(1) {
    val more: Int = twice + 1
}

class Extended(val n: Int) {
    val at: Int = kept()
}

class Stored(val n: Int) {
    val more: Int = n + this.n
}

class Computed(val n: Int) {
    val twice: Int get() = n * 2
    val more: Int = twice + 1
}

abstract class Asked {
    abstract val n: Int
    val more: Int = n + 1
}

class Answered : Asked() {
    override val n: Int = 1
}

data class Shown(val n: Int) {
    val text: String = "$this"
}

class Referred(val n: Int) {
    val read: IntSupplier = IntSupplier(::count)
    fun count(): Int = n
}

class Scoped(val n: Int) {
    var m: Int = 0

    init {
        once { m = n }
    }
}

class ScopedCall(val n: Int) {
    var m: Int = 0

    init {
        once { m = count() }
    }

    fun count(): Int = n
}

class Applied(val n: Int) {
    var m: Int = 0

    init {
        apply { m = 1 }
    }
}

class Local(val n: Int) {
    val m: Int

    init {
        fun twice(k: Int): Int = k * 2
        m = twice(n)
    }
}

class LocalCall(val n: Int) {
    val m: Int

    init {
        fun twice(k: Int): Int = k * count()
        m = twice(n)
    }

    fun count(): Int = 2
}

class Unnamed(val n: Int) {
    val it: Any = object : Any() {
        override fun toString(): String = "it"
    }
}

class UnnamedWith(val n: Int) {
    val it: Any = object : Any() {
        override fun toString(): String = "it $n"
    }
}

class Shared(val n: Int) {
    val m: Int = made() + n

    companion object {
        fun made(): Int = 1
    }
}

enum class Color(val n: Int) {
    RED(1), BLUE(2);

    val plain: Int = n + 1
}

enum class Named {
    ONE, TWO;

    val text: String = name + ordinal
}

data class Point(val x: Int, val y: Int) {
    val sum: Int = x + y
}

data class Hashed(val x: Int) {
    val hash: Int = hashCode()
}

fun main() {
    println(LazyUnread(1).twice + LazyRead(1).more + LazyAlone(1).more + LazyBelow().more)
    println(Extended(1).at + Stored(1).more + Computed(1).more + Answered().more)
    println(Shown(1).text.length + Referred(1).read.asInt + Scoped(1).m + ScopedCall(1).m)
    println(Applied(1).m + Local(1).m + LocalCall(1).m + Shared(1).m + Point(1, 2).sum)
    println("${Unnamed(1).it} ${UnnamedWith(1).it} ${Color.RED.plain} ${Named.ONE.text} ${Hashed(1).hash}")
}
