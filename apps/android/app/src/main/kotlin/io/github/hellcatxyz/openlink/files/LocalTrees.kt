package io.github.hellcatxyz.openlink.files

import android.content.Context
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.net.Uri
import android.os.CancellationSignal
import android.provider.DocumentsContract as DC
import android.provider.DocumentsContract.Document as Doc
import io.github.hellcatxyz.openlink.trust.FolderShare
import io.github.hellcatxyz.openlink.trust.TrustRepository

/** Never query a picker result until its system provider and canonical tree form are verified. */
internal class LocalTrees(private val context: Context) {
    private val resolver = context.contentResolver
    private val read = Intent.FLAG_GRANT_READ_URI_PERMISSION
    private val write = Intent.FLAG_GRANT_WRITE_URI_PERMISSION

    @Suppress("DEPRECATION")
    fun root(tree: Uri): Uri {
        val authority = "com.android.externalstorage.documents"
        require(tree.scheme == "content" && tree.authority == authority && DC.isTreeUri(tree))
        val provider = requireNotNull(context.packageManager.resolveContentProvider(authority, 0))
        require(provider.packageName == "com.android.externalstorage" &&
            provider.applicationInfo.flags and ApplicationInfo.FLAG_SYSTEM != 0)
        val id = DC.getTreeDocumentId(tree)
        require(tree == DC.buildTreeDocumentUri(authority, id))
        return DC.buildDocumentUriUsingTree(tree, id)
    }

    fun granted(tree: Uri, writing: Boolean): Boolean = resolver.persistedUriPermissions.any {
        it.uri == tree && it.isReadPermission && (!writing || it.isWritePermission)
    }

    fun inspect(tree: Uri, signal: CancellationSignal? = null): String {
        val uri = root(tree)
        return requireNotNull(resolver.query(uri, arrayOf(Doc.COLUMN_DISPLAY_NAME, Doc.COLUMN_MIME_TYPE,
            Doc.COLUMN_FLAGS), null, null, null, signal)).use {
            require(it.moveToFirst() && it.getString(1) == Doc.MIME_TYPE_DIR)
            require(it.getInt(2) and Doc.FLAG_VIRTUAL_DOCUMENT == 0)
            requireNotNull(it.getString(0))
        }
    }

    fun add(trust: TrustRepository, tree: Uri, flags: Int) {
        val label = inspect(tree)
        require(flags and read != 0 && flags and Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION != 0)
        val before = trust.sharing.value
        val selected = root(tree)
        // Don't let a broader writable grant undermine a narrower read-only folder.
        for (folder in before.folders) {
            val other = root(Uri.parse(folder.tree))
            require(selected != other && !DC.isChildDocument(resolver, selected, other) &&
                !DC.isChildDocument(resolver, other, selected))
        }
        resolver.takePersistableUriPermission(tree, flags and (read or write))
        try {
            require(granted(tree, false))
            trust.changeSharing {
                require(it == before)
                it.copy(folders = it.folders + FolderShare(tree.toString(), label))
            }
        } catch (error: Exception) {
            release(tree)
            throw error
        }
    }

    fun release(tree: Uri) {
        if (granted(tree, false)) resolver.releasePersistableUriPermission(tree, read or write)
    }
}
