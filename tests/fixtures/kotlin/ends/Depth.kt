package depth

class Node {
    var next: Node? = null
    val own = IntArray(1)
    fun last(): Int {
        val n = next ?: return own[3]
        try { return n.last() } catch (e: IndexOutOfBoundsException) { return -3 }
    }
}
fun depth(n: Int, a: IntArray): Int {
    if (n > 0) { try { return depth(n - 1, a) } catch (e: ArrayIndexOutOfBoundsException) { return -n } }
    return a[a.size + n]
}
fun menu(lines: Iterator<String>): Int {
    val choice = lines.next().toInt()
    return try { if (choice == 0) 0 else menu(lines) } catch (e: NumberFormatException) { -1 }
}
fun undo(d: Int, a: IntArray): Int {
    val v = a[d]
    try { return undo(d + 1, a) + v } finally { println("undo $d") }
}
fun start() {
    println(depth(2, IntArray(3)))
    println(menu(listOf("1", "x").iterator()))
    val node = Node(); node.next = Node()
    println(node.last())
    println(undo(0, IntArray(2)))
}
