@file:JvmName("Shapes")

package geo

sealed interface Shape {
    val area: Double

    fun label(): String = "shape"
}

data class Circle(val r: Double) : Shape {
    override val area: Double get() = Math.PI * r * r
}

class Square(val side: Double) : Shape {
    override val area: Double = side * side

    override fun label(): String = "square"
}

data object Nowhere : Shape {
    override val area: Double get() = 0.0
}

fun List<Shape>.total(): Double = sumOf { it.area }
