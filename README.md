# Modrusetta

Drop a Fabric mod and see what two converters can bring to [Horizon](https://github.com/horizon-rust/horizon), the
Rust version of Minecraft. What Horizon can load, you install with one click, and take out again with another.

![Modrusetta after converting its test mod](docs/screenshot.png)

## What to expect

Horizon has no Java, so a Fabric `.jar` never runs in it. The two converters bring different parts across:

| Converter | What you get | Installable |
|---|---|---|
| [horizon-mod-porter](https://github.com/KubePixel/horizon-mod-porter) | Blocks, items, recipes, loot, textures and worldgen, plus a Rust project for the code | Yes. Modrusetta packs the content as a `.hmod` |
| [Horizon Translator](https://github.com/merenotnoonereal/Horizon-Translator) | Part of the Java code rewritten in Rust | No. It writes the older `.hnmod` format, which Horizon launcher 0.2.70 and later doesn't load |

- **Mods that add blocks, items and recipes** work best. Anything they do in code, such as machines or menus, is missing.
- **Mods that are all code**, such as minimaps, HUDs and Sodium, give you nothing to install.
- Horizon refuses to open a world when a mod's advancement, loot table or recipe is wrong. Modrusetta finds those files
  and leaves them out. They're listed in the report and in `left-out.md`.
- Blocks take the shape, hardness and sounds of the closest vanilla block.
- Try a converted mod in a new world first. Removing a mod removes its blocks from your worlds.

## Install

Run `Modrusetta-Setup-<version>.exe`. It installs for your user only. The installer isn't signed, so Windows may warn
you: choose **More info**, then **Run anyway**.

horizon-mod-porter comes with it. Horizon Translator has its own installer, and Modrusetta links to it.

Mods made for Minecraft versions before 26 may need Java and an internet connection the first time, because the porter
downloads name mappings. If Horizon Translator is installed, Modrusetta uses the Java that comes with it.

## Build the installer

On Windows, with [Rust](https://rustup.rs) and its Visual Studio C++ build tools, and Git, double-click
`build-installer.cmd`, or run:

```powershell
.\build-installer.ps1 -InstallTools
```

`-InstallTools` gets Inno Setup with winget when it's missing. The installer and a zip of it land in `dist\`. GitHub
Actions runs the same script on every push, then installs the result and converts a test mod with both converters.

## Where things go

| What | Where |
|---|---|
| Each conversion, with its reports and logs | `Documents\Modrusetta\<mod id>\` (change it in Settings) |
| Installed mods | `horizon-mods\` in Horizon's game folder, turned on in `horizon-mods.txt` |
| Settings | `%APPDATA%\Modrusetta\settings.json` |

## Without the window

```
Modrusetta.exe --convert mod.jar output-folder --accept-porter-terms
```

The result is written to `output-folder\result.txt`. `--accept-porter-terms` accepts
[horizon-mod-porter's terms](assets/porter-terms.txt).

## Licences

A converted mod still belongs to its author. Its licence decides whether you may share the conversion. The software
Modrusetta uses is listed in [THIRD-PARTY.md](THIRD-PARTY.md).
