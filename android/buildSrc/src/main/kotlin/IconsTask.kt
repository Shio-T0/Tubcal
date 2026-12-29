import javax.xml.parsers.DocumentBuilderFactory
import org.gradle.api.DefaultTask
import org.gradle.api.file.ConfigurableFileCollection
import org.gradle.api.file.DirectoryProperty
import org.gradle.api.tasks.CacheableTask
import org.gradle.api.tasks.InputFiles
import org.gradle.api.tasks.OutputDirectory
import org.gradle.api.tasks.PathSensitive
import org.gradle.api.tasks.PathSensitivity
import org.gradle.api.tasks.TaskAction
import org.w3c.dom.Element

/** Makes Android drawables (`ic_film`) of the desktop's icons, so there's one set of them. */
@CacheableTask
abstract class IconsTask : DefaultTask() {
    @get:InputFiles
    @get:PathSensitive(PathSensitivity.NAME_ONLY)
    abstract val icons: ConfigurableFileCollection

    @get:OutputDirectory
    abstract val out: DirectoryProperty

    @TaskAction
    fun make() {
        val dir = out.get().dir("drawable").asFile
        dir.deleteRecursively()
        dir.mkdirs()
        for (f in icons.files.sortedBy { it.name }) {
            if (f.extension != "svg") continue
            val name = "ic_" + f.nameWithoutExtension.replace('-', '_')
            dir.resolve("$name.xml").writeText(vector(DocumentBuilderFactory.newInstance().newDocumentBuilder().parse(f).documentElement))
        }
    }

    private fun Element.num(k: String, or: Double = 0.0) = getAttribute(k).removeSuffix("px").toDoubleOrNull() ?: or

    private fun vector(svg: Element): String {
        val box = svg.getAttribute("viewBox").split(' ', ',').filter(String::isNotBlank).map(String::toDouble)
        val (w, h) = if (box.size == 4) box[2] to box[3] else svg.num("width", 24.0) to svg.num("height", 24.0)
        val body = StringBuilder()
        fun walk(e: Element, look: Map<String, String>) {
            val mine = look + listOf("fill", "stroke", "stroke-width", "stroke-linecap", "stroke-linejoin", "opacity", "fill-opacity", "stroke-opacity")
                .filter { e.hasAttribute(it) }.associateWith { e.getAttribute(it) }
            shape(e)?.let { body.append(path(it, mine)) }
            val kids = e.childNodes
            for (i in 0 until kids.length) (kids.item(i) as? Element)?.let { walk(it, mine) }
        }
        walk(svg, mapOf("fill" to "#000"))
        return """<vector xmlns:android="http://schemas.android.com/apk/res/android" android:width="24dp" android:height="${24 * h / w}dp" android:viewportWidth="$w" android:viewportHeight="$h">
$body</vector>
"""
    }

    private fun shape(e: Element): String? = when (e.tagName) {
        "path" -> e.getAttribute("d")
        "line" -> "M${e.num("x1")} ${e.num("y1")}L${e.num("x2")} ${e.num("y2")}"
        "circle" -> round(e.num("cx"), e.num("cy"), e.num("r"), e.num("r"))
        "ellipse" -> round(e.num("cx"), e.num("cy"), e.num("rx"), e.num("ry"))
        "polyline", "polygon" -> e.getAttribute("points").trim().split(Regex("[ ,]+")).chunked(2)
            .joinToString("L", "M", if (e.tagName == "polygon") "z" else "") { "${it[0]} ${it[1]}" }
        "rect" -> {
            val (x, y, w, h) = listOf(e.num("x"), e.num("y"), e.num("width"), e.num("height"))
            val r = maxOf(e.num("rx"), e.num("ry"))
            if (r == 0.0) "M$x ${y}h${w}v${h}h${-w}z"
            else "M${x + r} ${y}h${w - 2 * r}a$r $r 0 0 1 $r ${r}v${h - 2 * r}a$r $r 0 0 1 ${-r} ${r}h${-(w - 2 * r)}a$r $r 0 0 1 ${-r} ${-r}v${-(h - 2 * r)}a$r $r 0 0 1 $r ${-r}z"
        }
        else -> null
    }

    private fun round(x: Double, y: Double, a: Double, b: Double) = "M${x - a} ${y}a$a $b 0 1 0 ${2 * a} 0a$a $b 0 1 0 ${-2 * a} 0z"

    private fun path(d: String, look: Map<String, String>): String {
        val black = "#FF000000"
        val fill = look["fill"].orEmpty().let { it.isNotEmpty() && it != "none" }
        val line = look["stroke"].orEmpty().let { it.isNotEmpty() && it != "none" }
        val dim = look["opacity"]?.toDoubleOrNull() ?: 1.0
        val out = StringBuilder("  <path android:pathData=\"$d\"")
        if (fill) out.append(" android:fillColor=\"$black\" android:fillAlpha=\"${dim * (look["fill-opacity"]?.toDoubleOrNull() ?: 1.0)}\"")
        if (line) {
            out.append(" android:strokeColor=\"$black\" android:strokeAlpha=\"${dim * (look["stroke-opacity"]?.toDoubleOrNull() ?: 1.0)}\"")
            out.append(" android:strokeWidth=\"${look["stroke-width"] ?: "1"}\"")
            look["stroke-linecap"]?.let { out.append(" android:strokeLineCap=\"$it\"") }
            look["stroke-linejoin"]?.let { out.append(" android:strokeLineJoin=\"$it\"") }
        }
        return out.append("/>\n").toString()
    }
}
