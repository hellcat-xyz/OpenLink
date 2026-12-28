# Phone Gallery

Gallery is available in v0.3 builds on both Windows and Android. Existing pairings still work.

![OpenLink's photo viewer showing a test image and its available media information](assets/gallery-photo.png)

## Choose what to share

1. On your phone, open OpenLink and select **Gallery access**.
2. Enable **Allow gallery access** for the paired PC. Approve the Android media prompt. On Android
   14 or later, you can choose a limited set and change it later from the same screen.
3. On Windows, open **Gallery**. Use **Albums & folders** to browse the folders Android exposes,
   or search by filename or album. **Recently added** covers the last 30 days.

Gallery is read-only. Turn its switch off on Android to end access for that PC. Clear the
thumbnail cache from the Gallery toolbar. Previews are held in memory while Gallery is open.
Files you explicitly downloaded and images you copied to the clipboard remain on Windows.

## Viewing and downloads

Use the photo viewer to inspect details, zoom, rotate or copy a photo. Rotation only affects
the viewer and its clipboard copy. Use the video player to play, seek or choose playback speed.
The Gallery preview limit is 32 MiB or 48 megapixels per photo. Clipboard copy is limited to
20 megapixels. For larger items, use **Download original**.

Enable **Send files to this PC** in Android's Files settings and **Receive files** for the phone
on Windows. Gallery downloads appear as regular incoming file offers. Accept the offer to save
the originals. Large selections and albums are split into offers of up to 64 files. The **Files**
page also shows progress, cancellation and the download destination.

## Troubleshooting

- **Gallery unavailable.** Update both apps. Pairing again is unnecessary.
- **Gallery access is off.** Check the per-PC switch in OpenLink and its media permission in
  Android Settings. The scope shown in OpenLink reflects the current Android grant.
- **A folder or item is missing.** Android exposes only MediaStore entries available to OpenLink.
  Check the selected media on Android. Private app folders and cloud-only items may be unavailable.
  The Android media provider controls whether location metadata is redacted.
- **A photo has no preview.** JPEG was verified in the Windows viewer. GIF, WebP and other image
  formats depend on the installed WebView2 decoder. HEIC, HEIF and RAW previews vary by platform
  and file. Download the original if it cannot be decoded.
- **A video buffers or will not play.** Try playback again after reconnecting. Playback depends on
  the container, codec, WebView2 and available bandwidth. H.264 in MP4 was verified on the
  Windows test host. HEVC availability varies. OpenLink does not transcode files.

Android's [selected media access guide](https://developer.android.com/about/versions/14/changes/partial-photo-video-access)
and Microsoft's [video playback guidance](https://learn.microsoft.com/en-us/troubleshoot/microsoft-edge/development/video-playback-issues)
describe the platform behavior.
