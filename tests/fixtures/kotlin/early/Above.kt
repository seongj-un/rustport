package above

var last: Base? = null
abstract class Base { fun register() { last = this; println(text()) }; abstract fun text(): String }
class Sub : Base { val word: String; constructor() { super.register(); word = "w" }; override fun text(): String = word }
fun start() { Sub() }
