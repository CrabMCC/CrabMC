# Crab Launcher Privacy Policy

This policy describes the Crab Launcher desktop application. It does not cover Minecraft itself, multiplayer servers, mods, linked websites, or other third-party services.

## Microsoft sign-in

Microsoft sign-in is optional. The launcher requests a device code from Microsoft, displays the verification page and code, and waits for you to authorize sign-in in your browser. You enter credentials on Microsoft's site, not in Crab Launcher. The launcher requests the `XboxLive.signin` and `offline_access` scopes so it can sign in and renew your session without prompting every time.

The launcher exchanges the Microsoft access token with Xbox services and uses the resulting Xbox authorization to obtain a Minecraft session. It checks the Java Edition entitlement and fetches the Minecraft profile through official Minecraft services. It may retrieve your active skin from Minecraft's texture service to display a local avatar. When launching with a Microsoft account, it passes the selected profile and Minecraft access token to the local game process.

## What is stored on your device

- **Credentials:** The Microsoft refresh token is stored in the operating system's credential vault through `keyring` (Secret Service on Linux, Credential Manager on Windows, and Keychain on macOS). The launcher keeps the current Minecraft access token in memory and does not fall back to saving credentials in a plaintext file. If the vault is unavailable, saving the account can fail. The launcher filters known tokens from the launch output it captures; logs can still contain other identifying information.
- **Account metadata:** The local `accounts.json` file stores items such as your Minecraft username and UUID, Xbox user ID when returned, active skin and cape URLs when available, account type, default-account selection, sign-in status, and relevant timestamps. It does not store tokens. Offline profiles use a local username and a UUID derived from it without requesting Microsoft sign-in.
- **Launcher and game data:** Settings, instance data, downloads, cached metadata and avatars, and captured game logs may remain on the device. Logs can contain usernames, file paths, server information, or other text emitted by the game or mods. Review them before sharing.

## Network requests and third parties

The launcher connects directly to Microsoft, Xbox, and Minecraft for authentication and profile checks. Game downloads, Java management, and content features can also contact Mojang or Minecraft download hosts, Java runtime distributors such as Adoptium, Azul, and IBM Semeru, modloader repositories, content APIs such as Modrinth and optional CurseForge, and download hosts referenced by those services or by modpacks. Requests can reveal your IP address and client information, as well as the search terms, versions, or files you request. If you configure a CurseForge API key, it is sent to CurseForge for its API requests.

The desktop launcher does not include a Crab-operated account service or a telemetry uploader. External services handle their own requests and data under their own policies, including the [Microsoft Privacy Statement](https://www.microsoft.com/privacy/privacystatement). After the game starts, Minecraft, mods, and multiplayer servers can make network requests of their own.

## Removing local data

Use **Settings → Accounts → Remove** to remove the account entry and delete its saved credentials from the system vault. This does not revoke access at Microsoft, sign out a running game or browser session, or delete existing avatars, logs, instances, or backups. You can remove remaining local files separately; use the data and cache paths shown in launcher settings and back up worlds you want to keep. Use your Microsoft account settings to manage permissions on Microsoft's side.

See also the [Terms of Use](TERMS.md).
