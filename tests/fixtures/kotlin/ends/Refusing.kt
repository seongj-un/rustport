package refusing

val NAMES: List<String?> = java.util.List.of("a")
fun listed(s: String?): Boolean = NAMES.contains(s)
fun keyed(s: String?): Boolean = java.util.Map.of<String?, Int>("a", 1).containsKey(s)
fun push(d: java.util.Deque<String?>, s: String?) { d.push(s) }
fun put(m: MutableMap<String?, Int>, s: String?) { m[s] = 1 }
fun t(r: () -> Unit) { try { r(); println("ok") } catch (e: NullPointerException) { println("caught") } }
fun start(args: Array<String>) {
    val s = args.getOrNull(0)
    t { listed(s) }; t { keyed(s) }; t { push(java.util.ArrayDeque(), s) }; t { put(java.util.TreeMap(), s) }
}
