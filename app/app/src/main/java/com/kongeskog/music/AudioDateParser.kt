package com.kongeskog.music

import org.json.JSONObject
import java.io.File
import java.io.RandomAccessFile
import java.nio.charset.Charset
import java.util.Calendar
import java.util.TimeZone

data class ParsedDate(
    val epochSec: Long,
    val yearOnly: Boolean = false,
)

/**
 * Lightweight, header-only parser for embedded publication / release dates in audio files:
 * - ID3v2.3 / ID3v2.4 (MP3): `TDRL`, `TDRC`, `TYER` + `TDAT`
 * - MP4 / M4A / M4B: `moov/udta/meta/ilst/©day`
 *
 * Also reads Ferry's optional `/storage/emulated/0/Music/.ferry-metadata.json` sidecar so
 * previously synced episodes display their real upload dates without re-downloading.
 */
object AudioDateParser {
    private val ISO_YMD = Regex("""^(\d{4})-(\d{1,2})-(\d{1,2})""")
    private val COMPACT_YMD = Regex("""^(\d{4})(\d{2})(\d{2})(?:\D|$)""")
    private val ISO_YM = Regex("""^(\d{4})-(\d{1,2})(?:\D|$)""")
    private val YEAR_ONLY = Regex("""^(\d{4})(?:\D|$)""")
    private val FILENAME_YMD = Regex("""^(\d{4})-(\d{2})-(\d{2})[\s_-]""")

    fun parseFile(file: File): ParsedDate? {
        if (!file.isFile || file.length() < 16L) return null
        return try {
            RandomAccessFile(file, "r").use { raf ->
                val head = ByteArray(12)
                if (raf.read(head) < 12) return null
                when {
                    head[0] == 'I'.code.toByte() && head[1] == 'D'.code.toByte() && head[2] == '3'.code.toByte() ->
                        parseId3v2(raf, head)
                    head[4] == 'f'.code.toByte() && head[5] == 't'.code.toByte() &&
                        head[6] == 'y'.code.toByte() && head[7] == 'p'.code.toByte() ->
                        parseMp4Date(raf, file.length())
                    else -> null
                }
            }
        } catch (_: Exception) {
            null
        }
    }

    fun parseFilenameDate(file: File): ParsedDate? {
        val m = FILENAME_YMD.find(file.name) ?: return null
        val y = m.groupValues[1].toIntOrNull() ?: return null
        val mo = m.groupValues[2].toIntOrNull() ?: return null
        val d = m.groupValues[3].toIntOrNull() ?: return null
        return buildUtcDate(y, mo, d, yearOnly = false)
    }

    fun parseDateString(raw: String): ParsedDate? {
        val s = raw.trim().trim('\u0000')
        if (s.isEmpty()) return null
        ISO_YMD.find(s)?.let { m ->
            val y = m.groupValues[1].toIntOrNull() ?: return null
            val mo = m.groupValues[2].toIntOrNull() ?: return null
            val d = m.groupValues[3].toIntOrNull() ?: return null
            return buildUtcDate(y, mo, d, yearOnly = false)
        }
        COMPACT_YMD.find(s)?.let { m ->
            val y = m.groupValues[1].toIntOrNull() ?: return null
            val mo = m.groupValues[2].toIntOrNull() ?: return null
            val d = m.groupValues[3].toIntOrNull() ?: return null
            return buildUtcDate(y, mo, d, yearOnly = false)
        }
        ISO_YM.find(s)?.let { m ->
            val y = m.groupValues[1].toIntOrNull() ?: return null
            val mo = m.groupValues[2].toIntOrNull() ?: return null
            return buildUtcDate(y, mo, 1, yearOnly = false)
        }
        YEAR_ONLY.find(s)?.let { m ->
            val y = m.groupValues[1].toIntOrNull() ?: return null
            return buildUtcDate(y, 1, 1, yearOnly = true)
        }
        return null
    }

    fun loadFerryMetadata(file: File): Map<String, Long> {
        if (!file.isFile) return emptyMap()
        return try {
            val root = JSONObject(file.readText(Charsets.UTF_8))
            val out = HashMap<String, Long>()
            val keys = root.keys()
            while (keys.hasNext()) {
                val path = keys.next()
                val obj = root.optJSONObject(path) ?: continue
                if (obj.has("published_at") && !obj.isNull("published_at")) {
                    val ts = obj.optLong("published_at", 0L)
                    if (ts > 0L) out[path] = ts
                }
            }
            out
        } catch (_: Exception) {
            emptyMap()
        }
    }

    private fun parseId3v2(raf: RandomAccessFile, head: ByteArray): ParsedDate? {
        val version = head[3].toInt() and 0xFF
        if (version != 3 && version != 4) return null
        val flags = head[5].toInt() and 0xFF
        val tagSize = syncsafeInt(head, 6)
        if (tagSize <= 0) return null
        val endPos = (10L + tagSize).coerceAtMost(raf.length())
        var pos = 10L

        // Skip optional extended header.
        if ((flags and 0x40) != 0 && pos + 4 <= endPos) {
            raf.seek(pos)
            val ext = ByteArray(4)
            if (raf.read(ext) == 4) {
                val extSize = if (version == 4) syncsafeInt(ext, 0) else bigEndianInt(ext, 0)
                pos += if (version == 4) extSize.toLong() else (extSize + 4).toLong()
            }
        }

        var tdrl: String? = null
        var tdrc: String? = null
        var tyer: String? = null
        var tdat: String? = null
        val frameHdr = ByteArray(10)

        while (pos + 10 <= endPos) {
            raf.seek(pos)
            if (raf.read(frameHdr) < 10) break
            if (frameHdr[0].toInt() == 0) break // padding
            val id = String(frameHdr, 0, 4, Charsets.ISO_8859_1)
            val size = if (version == 4) syncsafeInt(frameHdr, 4) else bigEndianInt(frameHdr, 4)
            if (size <= 0 || pos + 10L + size > endPos) break
            val nextPos = pos + 10L + size

            if ((id == "TDRL" || id == "TDRC" || id == "TYER" || id == "TDAT") && size in 2..256) {
                val data = ByteArray(size)
                if (raf.read(data) == size) {
                    val value = decodeId3Text(data)
                    when (id) {
                        "TDRL" -> if (tdrl == null) tdrl = value
                        "TDRC" -> if (tdrc == null) tdrc = value
                        "TYER" -> if (tyer == null) tyer = value
                        "TDAT" -> if (tdat == null) tdat = value
                    }
                    if (tdrl != null) break
                }
            }
            pos = nextPos
        }

        tdrl?.let(::parseDateString)?.let { return it }
        tdrc?.let(::parseDateString)?.let { return it }
        if (tyer != null && tdat != null) {
            val y = tyer.trim().take(4).toIntOrNull()
            val clean = tdat.trim().filter { it.isDigit() }
            if (y != null && clean.length == 4) {
                // ID3v2.3 TDAT format is DDMM
                val d = clean.substring(0, 2).toIntOrNull()
                val m = clean.substring(2, 4).toIntOrNull()
                if (m != null && d != null) {
                    buildUtcDate(y, m, d, yearOnly = false)?.let { return it }
                }
            }
        }
        return tyer?.let(::parseDateString)
    }

    private fun decodeId3Text(data: ByteArray): String {
        if (data.size <= 1) return ""
        val enc = data[0].toInt() and 0xFF
        val raw = when (enc) {
            0 -> String(data, 1, data.size - 1, Charsets.ISO_8859_1)
            1 -> String(data, 1, data.size - 1, Charset.forName("UTF-16"))
            2 -> String(data, 1, data.size - 1, Charsets.UTF_16BE)
            3 -> String(data, 1, data.size - 1, Charsets.UTF_8)
            else -> String(data, 1, data.size - 1, Charsets.UTF_8)
        }
        return raw.substringBefore('\u0000').trim()
    }

    private fun parseMp4Date(raf: RandomAccessFile, fileLen: Long): ParsedDate? {
        val moov = findMp4Box(raf, 0L, fileLen, "moov") ?: return null
        val udta = findMp4Box(raf, moov.dataStart, moov.end, "udta") ?: return null
        val meta = findMp4Box(raf, udta.dataStart, udta.end, "meta") ?: return null
        // FullBox: 4 bytes version + flags before child boxes.
        val ilst = findMp4Box(raf, meta.dataStart + 4L, meta.end, "ilst") ?: return null
        val day = findMp4Box(raf, ilst.dataStart, ilst.end, "\u00A9day") ?: return null
        val data = findMp4Box(raf, day.dataStart, day.end, "data") ?: return null
        val textStart = data.dataStart + 8L // type (4) + locale (4)
        val textLen = (data.end - textStart).toInt()
        if (textLen <= 0 || textLen > 256) return null
        val buf = ByteArray(textLen)
        raf.seek(textStart)
        if (raf.read(buf) != textLen) return null
        return parseDateString(String(buf, Charsets.UTF_8))
    }

    private data class Mp4Box(val dataStart: Long, val end: Long)

    private fun findMp4Box(raf: RandomAccessFile, start: Long, limit: Long, target: String): Mp4Box? {
        var pos = start
        val hdr = ByteArray(8)
        val ext = ByteArray(8)
        while (pos + 8L <= limit) {
            raf.seek(pos)
            if (raf.read(hdr) < 8) return null
            val size32 = bigEndianInt(hdr, 0).toLong() and 0xFFFFFFFFL
            val type = String(hdr, 4, 4, Charsets.ISO_8859_1)
            val headerLen: Long
            val boxSize: Long
            when (size32) {
                0L -> {
                    headerLen = 8L
                    boxSize = limit - pos
                }
                1L -> {
                    if (pos + 16L > limit || raf.read(ext) < 8) return null
                    headerLen = 16L
                    boxSize = bigEndianLong(ext)
                }
                else -> {
                    headerLen = 8L
                    boxSize = size32
                }
            }
            if (boxSize < headerLen || pos + boxSize > limit) return null
            if (type == target) {
                return Mp4Box(pos + headerLen, pos + boxSize)
            }
            pos += boxSize
        }
        return null
    }

    private fun buildUtcDate(year: Int, month: Int, day: Int, yearOnly: Boolean): ParsedDate? {
        if (year !in 1900..2100 || month !in 1..12 || day !in 1..31) return null
        val cal = Calendar.getInstance(TimeZone.getTimeZone("UTC")).apply {
            clear()
            set(year, month - 1, day, 12, 0, 0)
        }
        return ParsedDate(cal.timeInMillis / 1000L, yearOnly)
    }

    private fun syncsafeInt(b: ByteArray, off: Int): Int =
        ((b[off].toInt() and 0x7F) shl 21) or
            ((b[off + 1].toInt() and 0x7F) shl 14) or
            ((b[off + 2].toInt() and 0x7F) shl 7) or
            (b[off + 3].toInt() and 0x7F)

    private fun bigEndianInt(b: ByteArray, off: Int): Int =
        ((b[off].toInt() and 0xFF) shl 24) or
            ((b[off + 1].toInt() and 0xFF) shl 16) or
            ((b[off + 2].toInt() and 0xFF) shl 8) or
            (b[off + 3].toInt() and 0xFF)

    private fun bigEndianLong(b: ByteArray): Long {
        var v = 0L
        for (i in 0 until 8) {
            v = (v shl 8) or (b[i].toLong() and 0xFFL)
        }
        return v
    }
}
