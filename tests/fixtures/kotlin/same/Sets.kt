package sets

class P(val x: Int)
class Q(val x: Int)
class R(val x: Int)
class T(val x: Int)
class U(val x: Int)
data class V(val x: Int)
fun start() {
    println(listOf(P(1), P(1)).toSet().size)
    println(setOf(Q(1), Q(1)).size)
    println(listOf(R(1), R(1)).distinct().size)
    println(T(1) === T(1))
    println(listOf(U(1)).associateWith { it.x }.size)
    println(setOf(V(1), V(1)).size)
}
