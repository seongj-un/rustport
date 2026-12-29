interface Val

class InWith : Val

class InUp : Val

class InNode : Val

class InLow : Val

class InCast : Val

class InList : Val

class InDeep : Val

class InFull : Val

class InMap : Val

class Sure : Val {
    override fun toString(): String = "sure"
}

enum class Color {
    RED, GREEN
}

/** A value of a type below its own goes in. */
class Box<T>(var v: T) {
    fun <U : T> with(u: U) {
        v = u
    }
}

class Chain<T>(t: T) {
    var first: Node = Node(t)

    inner class Node(var v: T) {
        fun set(t: T) {
            v = t
        }
    }
}

open class Base<T>(var v: T)

/** What it holds is in its declaration only. */
class Low : Base<Val>(InLow()) {
    override fun toString(): String = "low"
}

class Case<T>(var v: T)

class Shelf<T>(var v: T)

data class Full<T>(val held: T)

/** It holds nothing but what has a text of its own. */
class Plain<T>(var v: T)

fun <T, U : T> up(u: U): T = u

fun with() {
    val b = Box<Val>(Sure())
    b.with(InWith())
    println(b.v)
}

fun inner() {
    val c = Chain<Val>(Sure())
    c.first.set(InNode())
    println(c.first.v)
}

fun found(o: Any) {
    if (o is Base<*>) {
        println(o.v)
    }
}

fun cast() {
    val o: Any = Case<Val>(InCast())
    println((o as Case<*>).v)
}

fun listed() {
    val all: MutableList<Val> = mutableListOf()
    all.add(InList())
    val o: Any = all
    if (o is List<*>) {
        println(o[0])
    }
}

fun deeper() {
    val o: Any = listOf(listOf(InDeep()))
    if (o is List<*>) {
        val all = o[0]
        if (all is List<*>) {
            println(all[0])
        }
    }
}

fun taken() {
    val o: Any = Full<Val>(InFull())
    if (o is Full<*>) {
        val (held) = o
        println(held)
    }
}

fun entries() {
    val all: MutableMap<String, Val> = mutableMapOf()
    all["k"] = InMap()
    val o: Any = all
    if (o is Map<*, *>) {
        println(o["k"])
    }
}

fun order() {
    val o: Any = Shelf<Collection<Color>>(HashSet(listOf(Color.RED, Color.GREEN)))
    if (o is Shelf<*>) {
        println(o.v)
    }
}

fun sure() {
    val o: Any = Plain(Sure())
    if (o is Plain<*>) {
        println(o.v)
    }
    val p: Any = listOf(Sure())
    if (p is List<*>) {
        println(p[0])
    }
    val q: Any = mapOf("k" to listOf(Color.RED))
    if (q is Map<*, *>) {
        println(q["k"])
    }
}

/** Another box: what the first one holds is not in it. */
fun mixed() {
    val a = Box("a")
    println(a.v)
    val b = Box(Sure())
    println(b.v)
}

fun withNull(): String? {
    val b = Box<String?>("x")
    b.with(null)
    return b.v
}

fun withText(): String {
    val b = Box("x")
    b.with("y")
    return b.v
}

fun foundNull(): Any? {
    val all: MutableList<String?> = mutableListOf()
    all.add(null)
    val o: Any = all
    return if (o is List<*>) o[0] else "x"
}

fun main(args: Array<String>) {
    with()
    println(up<Val, InUp>(InUp()))
    inner()
    found(Low())
    cast()
    listed()
    deeper()
    taken()
    entries()
    order()
    sure()
    mixed()
    println(withNull() + withText() + (foundNull() == null))
}
