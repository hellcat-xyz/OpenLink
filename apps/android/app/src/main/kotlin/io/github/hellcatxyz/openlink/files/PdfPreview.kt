package io.github.hellcatxyz.openlink.files

import android.app.Service
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.ServiceConnection
import android.graphics.Bitmap
import android.graphics.Color
import android.graphics.pdf.PdfRenderer
import android.os.*
import java.io.ByteArrayOutputStream
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.TimeUnit

/** A disposable process with no app permissions receives just one read-only descriptor. */
class PdfPreview : Service() {
    private val thread = HandlerThread("pdf-preview")
    override fun onCreate() {
        super.onCreate()
        thread.start()
    }

    override fun onBind(intent: Intent): IBinder = Messenger(Handler(thread.looper) { request ->
        val result = runCatching {
            (request.obj as ParcelFileDescriptor).use { fd ->
                require(fd.statSize in 1L..MAX_PDF)
                PdfRenderer(fd).use { renderer ->
                    renderer.openPage(0).use { page ->
                        val scale = 1024.0 / maxOf(page.width, page.height).coerceAtLeast(1)
                        val bitmap = Bitmap.createBitmap((page.width * scale).toInt().coerceIn(1, 1024),
                            (page.height * scale).toInt().coerceIn(1, 1024), Bitmap.Config.ARGB_8888)
                        try {
                            bitmap.eraseColor(Color.WHITE)
                            page.render(bitmap, null, null, PdfRenderer.Page.RENDER_MODE_FOR_DISPLAY)
                            val out = ByteArrayOutputStream()
                            require(bitmap.compress(Bitmap.CompressFormat.JPEG, 80, out) && out.size() <= MAX_REPLY)
                            out.toByteArray()
                        } finally { bitmap.recycle() }
                    }
                }
            }
        }.getOrDefault(ByteArray(0))
        runCatching {
            request.replyTo.send(Message.obtain().apply { data = Bundle().apply { putByteArray("page", result) } })
        }
        true
    }).binder

    override fun onDestroy() {
        thread.quit()
        super.onDestroy()
    }

    companion object {
        private const val MAX_PDF = 16L * 1024 * 1024
        private const val MAX_REPLY = 256 * 1024

        internal fun firstPage(context: Context, fd: ParcelFileDescriptor, signal: CancellationSignal): ByteArray {
            if (fd.statSize !in 1L..MAX_PDF) throw FolderError(4)
            val replies = ArrayBlockingQueue<ByteArray>(1)
            val response = Messenger(Handler(Looper.getMainLooper()) {
                replies.offer(runCatching { it.data.getByteArray("page") }.getOrNull() ?: ByteArray(0))
                true
            })
            val service = object : ServiceConnection {
                override fun onServiceConnected(name: ComponentName, binder: IBinder) {
                    runCatching {
                        signal.throwIfCanceled()
                        Messenger(binder).send(Message.obtain().apply { obj = fd; replyTo = response })
                    }.onFailure { replies.offer(ByteArray(0)) }
                }
                override fun onServiceDisconnected(name: ComponentName) { replies.offer(ByteArray(0)) }
            }
            if (!context.bindService(Intent(context, PdfPreview::class.java), service, Context.BIND_AUTO_CREATE))
                throw FolderError(4)
            try {
                signal.setOnCancelListener { replies.offer(ByteArray(0)) }
                return replies.poll(8, TimeUnit.SECONDS)?.takeIf { it.size in 1..MAX_REPLY } ?: throw FolderError(4)
            } finally {
                signal.setOnCancelListener(null)
                context.unbindService(service)
            }
        }
    }
}
