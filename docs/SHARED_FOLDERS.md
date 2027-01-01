# Shared folders on Android (development)

OpenLink can browse folders you pick on your phone. Both apps need the explorer
capability. No network drive, storage server, cloud provider or background sync is involved.

## Set up

1. Pair the PC and phone in OpenLink. Open **Files** on Android, or use **Settings →
   Shared folders** to manage existing grants while unpaired.
2. Choose **Add local folder**. Pick a dedicated subfolder in Android's system picker
   and confirm **Use this folder**. OpenLink accepts only the system Android external
   storage documents provider. Android restricts the volume root, Downloads root
   and protected app folders. Some manufacturers may use unsupported providers.
3. Check the folder's label. Turn on the individual PC for read-only access. Only enable
   **Allow changes** if you trust that PC to create, move and permanently delete content.
   Enable **Allow remote browsing**. New folders start with no allowed PCs.
4. Open **Files → Browse** on Windows. Choose the phone if more than one is connected.
   **Transfers** still handles ordinary offers. Those permissions are independent.

Disable browsing to suspend all folder access. Disable one PC or revoke a folder to
remove that grant. Unpairing removes that PC from every share. Existing copies stay
on the receiving device. If a folder is moved or its Android permission is lost, revoke
the unavailable share and pick it again.

After changing access, wait for the PC to refresh its shared folders. If
you see **Reconnect**, use it and reopen the folder before selecting any
missing files. A disconnected session cannot confirm the outcome of the
last operation.

## Browse and manage

Double-click a folder or select it and press Enter. Use the breadcrumbs or Alt+Left
and Alt+Right to navigate. F5 refreshes. Search filters names here. **Include subfolders**
runs an on-demand search bounded to six levels, 64 directories, about 4,096 entries
or 15 seconds. Stop ends further page requests. There is no persistent phone index.

Use Ctrl or Shift for multi-selection and Ctrl+A for all loaded matches. Right-click
for available operations. F2 renames, Ctrl+C copies files, Ctrl+X cuts, Ctrl+V pastes,
and Delete asks for permanent deletion. Moves require the same shared tree and native
provider support. Copying files verifies the destination before publishing it.
Folder copies within Android and cross-share moves are unavailable.

Use **Upload**, **Upload folder**, or drop items on a writable directory. Native drops
consider the first 64 items. Download prompts for a Windows folder. A batch is limited
to 4,096 entries and 32 levels, one file at a time. Windows rejects links and junctions
and sanitizes names. Skip or keep both on conflicts. Moving skips known conflicts.
The provider may adjust a name. Existing folders are never merged automatically.
Unknown-length files cannot transfer. There is no safe conditional replacement.

### Continue an interrupted transfer

Refresh and inspect the destination first. A connection can fail after publication
but before confirmation. Leave completed files in place and select only missing
files, using the same source, PC, share and destination. For a partly copied
folder, open the matching subfolder and select its missing files individually.

With two compatible apps, OpenLink can reuse a verified prefix for an unchanged
file from 8 MiB through 1 GiB. The provider must support seeking and report a
revision. The receiver needs space for private staging and the final copy.
Hashing before and after the transfer can take time. The transfer panel shows
how many bytes were reused. Older versions, changed files, incompatible streams
and unavailable checkpoints start from zero. There is no background retry.

A cancelled transfer may leave private data on the receiver. Up to two recent
prefixes are retained for up to 24 hours of eligibility. Cleanup runs at startup
and on later checkpoint use. Changing the folder permissions or unpairing
invalidates previous checkpoints. Already verified files and new directories remain. Android staging uses a random
OpenLink-*.part name until verification. A process kill or lost OS permission can
leave one behind. Check that no transfer is running before removing a partial.

Open properties for an on-demand preview. Android can supply a small image thumbnail
and render the first page of a local PDF up to 16 MiB. Text is limited to 256 KiB
and selected audio/video formats to 2 MiB. Playback depends on WebView2 codecs.
Unsupported items show metadata. Download never launches the file.
