package own

data class Card(val suit: String, val rank: Int) { override fun toString() = "$rank of $suit" }
data class Key(val a: Int, val b: Int) {
    override fun equals(other: Any?) = other is Key && other.a == a
    override fun hashCode() = a
}
fun start() { println("${Card("a", 1)} ${Key(1, 2) == Key(1, 3)}") }
