import java.io.File
import java.io.FileWriter
import java.nio.file.Files
import java.nio.file.Path
import java.nio.file.StandardOpenOption

fun text(path: Path) {
    Files.writeString(path, "x")
}

fun added(path: Path) {
    Files.writeString(path, "x", StandardOpenOption.APPEND)
}

fun writer(file: File, more: Boolean) {
    FileWriter(file, more).use { out -> out.write("x") }
}

fun folder(file: File) {
    println(file.mkdirs())
}

fun folders(path: Path) {
    Files.createDirectories(path)
}

fun read(path: Path): String = Files.readString(path)

fun main(args: Array<String>) {
    text(Path.of("a"))
    added(Path.of("a"))
    writer(File("b"), true)
    folder(File("c"))
    folders(Path.of("d"))
    println(read(Path.of("a")))
}
