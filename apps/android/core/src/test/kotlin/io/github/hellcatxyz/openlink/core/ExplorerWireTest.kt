package io.github.hellcatxyz.openlink.core

import io.github.hellcatxyz.openlink.core.protocol.ExplorerWire
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertThrows
import org.junit.jupiter.api.Test
import java.io.File
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonArray

class ExplorerWireTest {
    private val id = "AAAAAAAAAAAAAAAAAAAAAA"

    @Test fun readsSharedRequestSequence() {
        val file = File(System.getProperty("openlink.fixtures"), "explorer/requests.json")
        val wire = ExplorerWire()
        val requests = Json.parseToJsonElement(file.readText()).jsonArray.map { wire.decode(it.toString().toByteArray()) }
        assertEquals((1..13).toList(), requests.map { it.seq })
        assertEquals(96, requests[1].offset)
        assertEquals(4294967297L, requests.last().size)
        assertEquals(requests[5].to, requests[6].to)
    }

    @Test fun replayAndOutOfOrder() {
        val wire = ExplorerWire()
        val delete = """{"op":"delete","seq":2,"id":"$id"}""".toByteArray()
        assertEquals(id, wire.decode(delete).id)
        assertThrows(IllegalArgumentException::class.java) { wire.decode(delete) }
        assertThrows(IllegalArgumentException::class.java) { wire.decode("""{"op":"roots","seq":1}""".toByteArray()) }
    }

    @Test fun rejectsForgedAndMalformedOperations() {
        for (body in listOf(
            """{"op":"roots","seq":1,"seq":2}""",
            """{"op":"stat","seq":1,"id":"content://provider/doc"}""",
            """{"op":"stat","seq":1,"id":"$id","authority":"other"}""",
            """{"op":"list","id":"$id","offset":-1,"seq":1}""",
            """{"op":"list","id":"$id","offset":16385,"seq":1}""",
            """{"op":"upload","id":"$id","name":"../escape","size":0,"keep":true,"seq":1}""",
            """{"op":"upload","id":"$id","name":"x","size":9007199254740992,"keep":true,"seq":1}""",
            """{"op":"rename","id":"$id","name":"x","keep":"true","seq":1}""",
            """{"op":"delete","seq":1,"id":"$id","recursive":true}""",
        )) assertThrows(IllegalArgumentException::class.java) { ExplorerWire().decode(body.toByteArray()) }
    }
}
