package own

class Unit2(val n: Int) {
    override fun equals(other: Any?): Boolean = super.equals(other)
    override fun hashCode(): Int = n
}
fun start() { println(Unit2(1) == Unit2(1)) }
