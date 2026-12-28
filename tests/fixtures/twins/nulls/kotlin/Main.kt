interface Rule {
    fun note(): String?
}

class Fixed(val note: String?) : Rule {
    override fun note(): String? = note
}

open class Box<T>(val held: T) {
    fun get(): T = held
}

class NoText : Box<String?>(null)

class Early {
    val before: String = text()
    val name: String = "x".trim()

    private fun text(): String = name
}

fun found(all: MutableMap<String, String>, key: String): String? = all[key]

fun length(text: String?): Int = if (text == null) 0 else text.length

fun plain(text: String): Int = text.length

fun count(any: Boolean): Int? = if (any) 1 else null

fun main(args: Array<String>) {
    val all = HashMap<String, String>()
    println(length(found(all, "a")) + plain("a"))
    println(count(true))
    val rule: Rule = Fixed(null)
    println(rule.note())
    println(NoText().get())
    println(Box("x").get())
    println(Early().before)
}
