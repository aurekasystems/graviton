# Desktop-Client: Architekturskizze

> Entwurf. Noch keine Implementierung. Der Client wird erst nach dem Friends-Prototyp (CLI) konkret.

## Entscheidung

**Tauri** (Rust-Kern + Web-UI). Gründe:

- Kryptografie, Erasure Coding und Netzwerk in Rust, eine Codebasis für Linux, macOS und Windows.
- Kleine Binaries und geringer Speicherbedarf gegenüber Electron, wichtig für einen dauerhaft laufenden Hintergrunddienst.
- Die UI kann Web-Technik aus der Sovereign Suite wiederverwenden.

Die Struktur orientiert sich an **kDrive** (Infomaniak): Hintergrund-Sync-Dienst, Tray-Icon, Einstellungsfenster, optionale Explorer-Integration. **Kein Fork**, nur das Bedienkonzept als Vorbild.

## Bausteine

```
┌───────────────────────────────────────────────┐
│  Tauri-App (UI-Prozess)                       │
│  ├─ Tray-Icon + Menü (Status, Pause, Öffnen)  │
│  ├─ Einstellungen (Web-UI)                    │
│  │   Ordner, Stufen/Knoten, Schlüssel,        │
│  │   Bandbreite, Zeitplan                     │
│  └─ Restore-Assistent                         │
└───────────────┬───────────────────────────────┘
                │ lokale IPC (Socket / Named Pipe)
┌───────────────▼───────────────────────────────┐
│  graviton-agent (Rust, Hintergrunddienst)     │
│  ├─ Watcher (Dateiänderungen, Snapshots)      │
│  ├─ Chunking + Verschlüsselung (pro Datei)    │
│  ├─ Erasure Coding (k-von-n)                  │
│  ├─ Placement (Verteilung auf Stufen/Knoten)  │
│  ├─ Transport (Headscale/WireGuard, später    │
│  │   S3 für Cloud-Knoten)                     │
│  ├─ Index (verschlüsselt, lokal + verteilt)   │
│  ├─ Repair (fehlende Teile neu verteilen)     │
│  └─ Audit-Antworten (Merkle-Challenges)       │
└───────────────┬───────────────────────────────┘
                │
┌───────────────▼───────────────────────────────┐
│  graviton-core (Rust-Bibliothek)              │
│  Gemeinsam genutzt von Agent, CLI, Tauri      │
└───────────────────────────────────────────────┘

Optional: Explorer-Integration
  macOS File Provider / Windows Cloud Files API /
  Overlay-Icons unter Linux (Nautilus/Dolphin)
```

## Grundsätze

- **Agent läuft ohne UI.** Die Tauri-App ist nur Steuerung und Anzeige. Backups laufen weiter, wenn das Fenster zu ist, und der Agent kann auch headless (Server, NAS) betrieben werden.
- **Ein Kern, mehrere Oberflächen.** `graviton-core` enthält die gesamte Logik; Agent, CLI (für den Prototyp) und Desktop-App sind dünne Hüllen.
- **Schlüssel verlassen den Agent nie im Klartext.** Speicherung im OS-Schlüsselbund (Keychain, Credential Manager, Secret Service).
- **Gedrosselt per Default.** Bandbreite und Speicherbeitrag für Peoples sind begrenzt und zeitplanbar.
- **Speicherknoten-Rolle optional.** Derselbe Agent kann zugleich Teile anderer speichern (Friends/Peoples), abschaltbar.

## Reihenfolge

1. `graviton-core` + CLI für den Friends-Prototyp.
2. `graviton-agent` als Dienst (systemd, launchd, Windows-Dienst).
3. Tauri-App mit Tray und Einstellungen.
4. Explorer-Integration zuletzt, nur wenn Bedarf.

## Offen

- IPC-Protokoll (z. B. JSON-RPC über lokalen Socket vs. gRPC).
- Code-Signing und Auto-Update (Tauri-Updater, Notarisierung macOS).
- Ob die Restore-Ansicht als „virtuelles Laufwerk“ (wie kDrive Lite Sync) oder nur als Assistent umgesetzt wird.
