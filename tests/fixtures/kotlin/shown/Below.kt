package below

class Bare { val n = 1 }
open class Up { var n = 0; fun parsed(s: String): Int = s.toInt(); fun next(): Int { n++; return n }; fun none(): String? = null; open fun told(): Int = 1 }
class Low : Up() { fun twice(): Int = next() + next() }
interface Has { val name: String; fun long(): Int = name.toInt() }
class Named(override val name: String) : Has
class Bad(m: String) : Exception(m)
fun hash(b: Bare) { println(b.hashCode()) }
fun text(b: Bare) { println(b.toString()) }
fun low(l: Low, s: String): Int = l.parsed(s)
fun far(n: Named): Int = n.long()
fun said(b: Bad): String? = b.message
fun start() {
    hash(Bare()); text(Bare())
    try { println(low(Low(), "x")) } catch (e: NumberFormatException) { println("bad") }
    try { println(far(Named("x"))) } catch (e: NumberFormatException) { println("bad") }
    println(Low().twice()); println(said(Bad("x")))
}
