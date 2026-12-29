package ways

class Given(s: String) { val a: String; init { if (s.isEmpty()) { a = "" } else if (s == "a") { a = s } else { a = "x" }; show() }; fun show() { println(a) } }
class Maybe(l: List<String>) { var a: String = ""; val b: String; init { l.forEach { a = it }; b = "x"; show() }; fun show() { println(a + b) } }
class Each(l: List<String>) { val b: String; init { l.forEach { show() }; b = "x" }; fun show() { println(b) } }
class Ends(s: String?) { val a: String; init { if (s == null) throw IllegalStateException() else { a = s }; show() }; fun show() { println(a) } }
class Closed(s: String) { val a: String; init { try { println(s) } finally { a = s }; show() }; fun show() { println(a) } }
class Filled(s: String) { val a: String; init { fill(); a = s; }; private fun fill() { if (all > 3) println(a) } }
val all = 4
open class Upper { init { told() }; open fun told() {} }
class Lower : Upper() { val a: String = "x".trim(); override fun told() { println(a) } }
fun start() { Given("a"); Maybe(listOf()); Each(listOf()); Ends("a"); Closed("a"); Filled("a"); Lower() }
