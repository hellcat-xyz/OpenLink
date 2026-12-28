package io.github.hellcatxyz.openlink.core.protocol

/** Gallery control messages. Each lease is claimed by its single-use token. */
public sealed interface GalleryMessage : Message {
    public data class Open(val token: String) : GalleryMessage {
        override val typeName: String get() = "gallery_open"

        init {
            require(isKey16(token)) { "token" }
        }
    }

    public data class Changed(val reset: Boolean = false) : GalleryMessage {
        override val typeName: String get() = "gallery_changed"
    }
}
