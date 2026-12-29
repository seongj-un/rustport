package thrown

interface Coded { val code: Int; val message: String? }
class Fail(override val code: Int) : RuntimeException(), Coded
interface Named { val name: String }
enum class Color : Named { RED }
fun length(c: Coded): Int = c.message!!.length
fun name(n: Named): String = n.name
fun start() {
    try { println(length(Fail(1))) } catch (e: NullPointerException) { println("null message") }
    println(name(Color.RED))
}
