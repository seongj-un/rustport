package handed

val all = mutableListOf<Any>()
fun tell(x: Any) { println(x) }
open class Told { inner class Mine { fun tell() = println(told()) }; open fun told(): String = "" }
class Direct { val name: String; init { In(); name = "x" }; inner class In { init { println(name) } } }
class Below : Told() { val name: String; init { Mine().tell(); name = "x" }; override fun told() = name }
class Referred : Told() { val name: String; init { val made = ::Mine; made(); name = "x" } }
class LazyOne { val name: String; init { val made = { In() }; made(); name = "x" }; inner class In { init { println(name) } } }
class Named { val name: String; init { val self = { this }; self(); name = "x" } }
class Late { val name: String; init { name = "x"; In() }; inner class In { init { println(name) } } }
class Local { val name: String; init { class Here { fun tell() = name }; Here().tell(); name = "x" } }
class Held { val name: String; init { Keeps(this); name = "x" } }
data class Keeps(val of: Held) { init { println(of.name) } }
class Unnamed { val name: String; init { object { fun tell() = println(name) }.tell(); name = "x" } }
class Listed { val name: String; init { all.add(this); name = "x" } }
class Viewed { val name: String; init { with(this) { all.add(this) }; name = "x" } }
class Method { val name: String; init { show(); name = "x" }; private fun show() { all.add(this) } }
class Safe { val name: String; val big: Int; init { val n = 1; name = "x$n"; big = listOf(1, n).sumOf { it } } }
class Bound { val name: String; init { val f = this::told; f(); name = "x" }; fun told() = name }
class Shown { val name: String; val label = "$this"; init { name = "x" }; override fun toString() = name }
class Applied { val name: String; init { apply { println(told()) }; name = "x" }; private fun told() = name }
class Read { val name: String; val first = told(); init { name = "x" }; private fun told() = name.length }
fun start() { Direct(); Below(); Referred(); LazyOne(); Named(); Late(); Local(); Held(); Unnamed(); Listed(); Viewed(); Method(); Safe(); Bound(); Shown(); Applied() }
