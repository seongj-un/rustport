package copied

class W(val x: Int)
fun start() { println(java.util.Set.copyOf(listOf(W(1), W(1))).size) }
