package app

import geo.Circle
import geo.Nowhere
import geo.Point
import geo.Square
import geo.total

fun main() {
    val shapes = listOf(Circle(1.0), Square(2.0), Nowhere)
    println(shapes.total())
    for (shape in shapes) println(shape.label())
    println(Point.of("3, 4") + Point.ZERO)
    println(Point(1, 2) dist Point(4, 6))
    println(Point(1, 2)[Point.DIMS - 1])
}
