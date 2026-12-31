package arguments

interface Visitor<R> { fun visit(n: Int): R }
class Eval : Visitor<String?> { override fun visit(n: Int) = if (n > 0) "n$n" else null }
class Show : Visitor<String> { override fun visit(n: Int) = "s$n" }
open class Base<T>(private val held: T) { fun get(): T = held }
class Sub : Base<String?>(null)
class Full : Base<String>("x")
fun start() { println(Eval().visit(0) + Show().visit(1) + Sub().get() + Full().get()) }
