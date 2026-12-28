package base
fun bad(n: Int): Int { if (n >= -99) throw IllegalStateException("b"); return n }
fun used(s: Sequence<Int>) { s.toList() }
fun usedAll(s: List<Sequence<Int>>) { for (e in s) e.toList() }
class Holder : Iterable<Int> {
    val act: () -> Int = { bad(1) }
    fun hit(n: Int): Int = bad(n)
    operator fun get(i: Int): Int = bad(i)
    operator fun set(i: Int, v: Int) { bad(i + v) }
    operator fun invoke(i: Int): Int = bad(i)
    operator fun plus(i: Int): Int = bad(i)
    operator fun contains(i: Int): Boolean = bad(i) > 0
    operator fun compareTo(o: Holder): Int = bad(1)
    operator fun inc(): Holder { bad(1); return this }
    operator fun plusAssign(i: Int) { bad(i) }
    operator fun component1(): Int = bad(1)
    operator fun rangeTo(i: Int): Int = bad(i)
    operator fun unaryMinus(): Int = bad(1)
    override fun iterator(): Iterator<Int> = object : Iterator<Int> { override fun hasNext(): Boolean = true; override fun next(): Int = bad(1) }
}
class Made(val n: Int) { init { bad(n) } }
class Eq { override fun equals(other: Any?): Boolean = bad(1) > 0; override fun hashCode(): Int = bad(1) }
data class Wrap(val e: Eq)
class Cmp : Comparable<Cmp> { override fun compareTo(other: Cmp): Int = bad(1) }
fun applied(f: () -> Int): Int = f()
fun Int.appliedTo(f: Int.() -> Int): Int = f()
fun made(): () -> Int = { bad(1) }
fun interface Act { fun act(n: Int): Int }
fun withDefault(n: Int = bad(1)): Int = n
class Prop { var v: Int get() = bad(1); set(value) { bad(value) } }
class Init { init { bad(1) } }
class InitField { val v = bad(1) }
class Comp { companion object { fun made(): Int = bad(1) } }
object Obj { fun touch(): Int = bad(1) }
open class Up { open fun hit(): Int = bad(1) }
class Sub : Up() { override fun hit(): Int = super.hit() }
val Int.wrong: Int get() = bad(this)
class LazyHas { val v by lazy { bad(1) } }
class Closing : AutoCloseable { override fun close() { bad(1) } }
