import java.util.function.Supplier

interface Visitor<R> {
    fun visit(n: Int): R
}

class Eval : Visitor<String?> {
    override fun visit(n: Int): String? = if (n > 0) "n" else null
}

class Show : Visitor<String> {
    override fun visit(n: Int): String = "s$n"
}

abstract class Expr {
    abstract fun <R> accept(visitor: Visitor<R>): R
}

class Num(val n: Int) : Expr() {
    override fun <R> accept(visitor: Visitor<R>): R = visitor.visit(n)
}

open class Base<T>(var held: T) {
    fun get(): T = held

    fun put(value: T) {
        held = value
    }
}

class Sub : Base<String?>(null)

class Full : Base<String>("x")

open class Mid(text: String?) : Base<String?>(text)

class Leaf : Mid(null)

class Outside : Base<String?>("x")

class Handed<T>(value: T) : Base<T?>(value) {
    fun clear() {
        put(null)
    }
}

fun interface Named : Supplier<String?>

fun interface Sure : Supplier<String>

class Chain<T> : Iterable<T> {
    inner class Node(val value: T) {
        var next: Node? = null
    }

    var head: Node? = null

    fun add(value: T) {
        val node = Node(value)
        node.next = head
        head = node
    }

    override fun iterator(): Iterator<T> = object : Iterator<T> {
        var at = head

        override fun hasNext(): Boolean = at != null

        override fun next(): T {
            val value = at!!.value
            at = at!!.next
            return value
        }
    }
}

fun <B : Base<String?>> take(base: B): String? = base.get()

fun <V : Visitor<String>> ask(visitor: V): String = visitor.visit(1)

fun said(expr: Expr): String = expr.accept(Show())

fun each(chain: Chain<String>): String {
    var last = "x"
    for (text in chain) {
        last = text
    }
    return last
}

fun main(args: Array<String>) {
    Outside().put(if (args.size > 9) "x" else null)
    val named = Named { null }
    val sure = Sure { "x" }
    val chain = Chain<String>()
    chain.add("a")
    println(named.get() + sure.get() + take(Sub()) + ask(Show()) + Eval().visit(0))
    println(Leaf().get() + Full().get() + Mid("x").get() + said(Num(1)) + each(chain))
}
