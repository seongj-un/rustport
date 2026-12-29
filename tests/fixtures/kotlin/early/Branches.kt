package branches

class Branch(c: Boolean) { val a: String; init { if (c) { a = "x" } else { show(); a = "y" } }; fun show() { println(a) } }
class Looped(n: Int) { var a: String = ""; val b: String; init { for (i in 0 until n) { a = "$i" }; show(); b = "y" }; fun show() { println(b) } }
class Tried(s: String) { val a: String; init { a = try { s.trim() } catch (e: Exception) { show(); "" } }; fun show() { println(a) } }
class Both(c: Boolean) { val a: String; init { if (c) a = "x" else a = "y"; show() }; fun show() { println(a) } }
class Elvis(s: String?) { val a: String; init { s?.let { show() }; a = s ?: "x" }; fun show() { println(a) } }
class Opt(s: String?) { val a: String; val n: Int; init { a = "x"; n = s?.length ?: 0; show() }; fun show() { println(a) } }
class Second { val a: String; constructor(c: Boolean) { if (c) { a = "x" } else { show(); a = "y" } }; constructor() { a = "z"; show() }; fun show() { println(a) } }
fun start() { Branch(true); Looped(1); Tried("a"); Both(true); Elvis(null); Opt(null); Second(true); Second() }
