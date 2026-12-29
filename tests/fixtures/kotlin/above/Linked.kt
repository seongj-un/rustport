package linked

class Linked<T> : Iterable<T> {
    inner class Node(val value: T) { var next: Node? = null; fun value(): T = value }
    inner class Walk : Iterator<T> {
        var at: Node? = head
        override fun hasNext() = at != null
        override fun next(): T { val value = at!!.value; at = at!!.next; return value }
    }
    var head: Node? = null
    fun push(value: T) { val node = Node(value); node.next = head; head = node }
    fun top(): T = head!!.value()
    override fun iterator(): Iterator<T> = Walk()
}
fun start() {
    val all = Linked<String>(); all.push("a"); all.push("b")
    for (s in all) println("${s.length}$s")
    println(all.top())
}
