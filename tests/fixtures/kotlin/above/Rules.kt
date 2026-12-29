package rules

interface Rule { val note: String?; val size: Int }
data class Fixed(override val note: String?, override val size: Int) : Rule
fun length(rule: Rule): Int = rule.note!!.length
fun start() {
    try { println(length(Fixed(null, 1))) } catch (e: NullPointerException) { println("null note") }
}
