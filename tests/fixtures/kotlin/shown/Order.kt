package order

enum class Color { RED, BLUE, GREEN, BLACK, WHITE }
interface Rule { val weights: Map<Color, Int> }
data class Fixed(override val weights: Map<Color, Int>) : Rule
fun show(rule: Rule) {
    for (e in rule.weights.entries) println(e.key)
}
fun start() {
    val w = HashMap<Color, Int>()
    for (c in Color.entries) w[c] = c.ordinal
    show(Fixed(w))
}
