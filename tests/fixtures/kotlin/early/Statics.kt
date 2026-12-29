package statics

val ONE = Copied()
val WORD = "w".trim()
class Copied { val copied: String = WORD }
object Later { val FIRST = first(); val SECOND = "s".trim(); fun first(): String = SECOND }
fun start() {
    println(ONE.copied)
    println(Later.FIRST)
}
