package removing

class Main {
    private val list = mutableListOf("", "a", "b")
    fun named() { for (s in list) { if (s.isEmpty()) this.list.remove(s) } }
}
fun each(l: MutableList<String>) { l.forEach { s -> if (s.isEmpty()) l.remove(s) } }
fun iterator(l: MutableList<String>) { val i = l.iterator(); while (i.hasNext()) { val s = i.next(); if (s.isEmpty()) l.remove(s) } }
fun added(l: MutableList<String>) { for (s in l) if (s == "a") l += "c" }
fun t(r: () -> Unit) { try { r(); println("ok") } catch (e: ConcurrentModificationException) { println("caught") } }
fun start() {
    t { each(mutableListOf("", "a", "b")) }
    t { iterator(mutableListOf("", "a", "b")) }
    t { Main().named() }
    t { added(mutableListOf("a", "b")) }
}
