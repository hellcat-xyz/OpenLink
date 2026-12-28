# Releasing

Versions use SemVer with a pre-release suffix (`0.3.0-alpha.1`) in `Cargo.toml`
(`workspace.package`) and `Cargo.lock`, `apps/desktop/package.json` (+ `package-lock.json`),
`apps/desktop/src-tauri/tauri.conf.json` and the Android `versionName`. The Android
`versionCode` is a plain integer that must increase with every published APK. It is `3` for
`0.3.0-alpha.1`.

## Android release key (once)

The key identifies every future update: Android refuses to update an installed APK signed with
a different key. Keep it, and a backup, outside the repository. Never commit it.

```powershell
# 1. A private folder outside the repository, readable only by you.
$dir = "$env:USERPROFILE\OpenLink-signing"
New-Item -ItemType Directory -Force $dir | Out-Null
icacls $dir /inheritance:r /grant:r "${env:USERNAME}:(OI)(CI)F" | Out-Null

# 2. Generate the key. keytool asks for the password interactively; choose a long, unique one
#    and store it in your password manager. Nothing secret appears on the command line.
& "D:\Android Studio\jbr\bin\keytool.exe" -genkeypair -v `
    -keystore "$dir\openlink-release.p12" -storetype PKCS12 `
    -alias openlink -keyalg RSA -keysize 4096 -validity 10000 `
    -dname "CN=OpenLink, O=hellcat-xyz"

# 3. Tell Gradle where the key is (no password in this file).
@"
storeFile=$($dir.Replace('\','/'))/openlink-release.p12
keyAlias=openlink
"@ | Set-Content -Encoding ASCII "$dir\signing.properties"
```

Back up `openlink-release.p12` (for example to an encrypted USB drive) together with the
password in your password manager. Losing either means users must uninstall to update.

## Signed release APK

```powershell
cd apps\android
$env:JAVA_HOME = "D:\Android Studio\jbr"
$env:OPENLINK_SIGNING_PROPERTIES = "$env:USERPROFILE\OpenLink-signing\signing.properties"
$secure = Read-Host "Keystore password" -AsSecureString
$env:OPENLINK_KEYSTORE_PASSWORD = [Net.NetworkCredential]::new('', $secure).Password
.\gradlew.bat --no-daemon --no-configuration-cache :app:assembleRelease
Remove-Item Env:OPENLINK_KEYSTORE_PASSWORD, Env:OPENLINK_SIGNING_PROPERTIES
```

Output: `apps/android/app/build/outputs/apk/release/app-release.apk` (signed). Without
`OPENLINK_SIGNING_PROPERTIES` Gradle produces `app-release-unsigned.apk`, which must not be
distributed. Verify:

```powershell
& "$env:LOCALAPPDATA\Android\Sdk\build-tools\36.0.0\apksigner.bat" verify --verbose --print-certs `
    apps\android\app\build\outputs\apk\release\app-release.apk
```

Expect `Verified using v3 scheme (APK Signature Scheme v3): true` and the release certificate:

| | |
|---|---|
| DN | `CN=xyz, OU=OpenLink, O=OpenLink, L=Asia, ST=Asia, C=IN` |
| Key | RSA 4096 |
| SHA-256 | `958167c050dcb2692ad15c7d866008c9d400628a6fb53ef2c378f73f33268def` |

With `minSdk 29`, the Android Gradle Plugin signs with scheme v3 only (v2 reports `false`; every
supported device verifies v3). A different digest means a different key: do not publish it.

## Windows installer

`cd apps\desktop; npm ci; npm run tauri build` produces
`target/release/bundle/nsis/OpenLink_<version>_x64-setup.exe`. It is not code-signed; Windows
SmartScreen shows "Unknown publisher" until the project has a code-signing certificate.

## Artifacts and checksums

Copy the installer to `OpenLink-windows-x64-setup.exe` and the signed APK to
`OpenLink-android.apk` in one folder, then:

```powershell
Get-ChildItem OpenLink-* | ForEach-Object {
    "{0}  {1}" -f (Get-FileHash $_ -Algorithm SHA256).Hash.ToLower(), $_.Name
} | Set-Content -Encoding ASCII SHA256SUMS.txt
```

## Publishing

Wait for the owner to sign and verify the Android APK, including its certificate and upgrade
from the previous public release. With explicit authorization, tag the verified commit, create
a GitHub pre-release and attach the Windows installer, signed APK, and `SHA256SUMS.txt`. Use the
[release notes](release-notes/v0.3.0-alpha.1.md) for the description. Update README download
links after the new assets are public and their URLs work.
