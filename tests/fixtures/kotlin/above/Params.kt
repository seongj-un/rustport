package params

interface Asked<R> { fun visit(n: Int): R }
abstract class Expr { abstract fun <R> accept(v: Asked<R>): R }
class Num(val n: Int) : Expr() { override fun <R> accept(v: Asked<R>): R = v.visit(n) }
class Said : Asked<String> { override fun visit(n: Int) = "s$n" }
fun start() { val e: Expr = Num(1); println(e.accept(Said())) }
