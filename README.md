# Graviton

> Codename für **aureka.space**. Status: **Konzeptphase**. Noch kein Produktcode in diesem Repo.

Graviton ist ein verteiltes, Ende-zu-Ende-verschlüsseltes Backup-System. Backups werden auf dem eigenen Gerät verschlüsselt, per Erasure Coding in Teile zerlegt und über drei Stufen von Speicherknoten verteilt. Kein Knoten sieht Klartext, und keine Stufe ist für sich allein nötig.

## Das Problem

- **Lokale Backups** gehen verloren, wenn das Haus abbrennt (oder bei Diebstahl, Ransomware, Wasserschaden).
- **Cloud-Backups** gehen verloren, wenn der Anbieter das Konto sperrt, pleitegeht oder den Dienst einstellt.
- Wer nur eines davon hat, kann alles verlieren.

## Die Idee

Man teilt Speicher mit anderen. Die Backups liegen verteilt wie bei einem RAID über viele Knoten. Alles wird clientseitig verschlüsselt, die Knoten speichern nur Zufallsdaten.

### Drei Stufen

| Stufe | Rolle | Deckt ab |
|---|---|---|
| **Friends** | Vertraute Personen, man kann sich anrufen. Schnelle Wiederherstellung (auch per USB-Platte), Schlüssel-Backup. | Anbieterausfall, Kontosperre |
| **Peoples** | Jeder gibt gedrosselt etwas Speicher her und bekommt dafür Platz, ohne Verpflichtung. Viele Knoten, weit verteilt, per Audit geprüft. | Lokale Katastrophen, Ausfall einzelner Bekannter |
| **Cloud** | Gemietete Knoten, Standort wählbar (AT/DE/CH). Sorgen für Verfügbarkeit, sind das Geschäftsmodell. | Fluktuation, Verfügbarkeit, SLA |

**Leitprinzip: Keine Stufe darf für sich allein nötig sein.**

Beispiel (nicht festgelegt): Erasure Coding **6-von-12**, verteilt als 3 Teile bei Friends, 5 bei Peoples, 4 in der Cloud. Fällt eine ganze Stufe aus, bleiben mindestens 7 Teile übrig, das Backup ist wiederherstellbar.

## Bisherige Entscheidungen

- **Keine Blockchain.** Ein signiertes Guthaben-Register beim Coordinator reicht.
- **Speichernachweise:** Merkle-Challenges auf zufällige Blöcke mit Zeitlimit. Prüfen kann auch ein Dritter, nicht nur der Besitzer. Das Ergebnis fließt in die Reputation (Uptime × GB).
- **Keine konvergente Verschlüsselung.** Zufälliger Schlüssel pro Datei. Auch Metadaten (Dateinamen, Struktur, Größen soweit möglich) werden verschlüsselt.
- **Desktop-Client:** Tauri (Rust-Kern + Web-UI), Aufbau ähnlich kDrive, aber kein Fork. Siehe [docs/architecture-desktop.md](docs/architecture-desktop.md).

Als Idee, noch nicht entschieden: **Schlüssel-Wiederherstellung über Shamir Secret Sharing** bei den Friends.

## Markt

Für Endkunden allein trägt sich das Modell wahrscheinlich nicht (Wuala, Symform und Space Monkey wurden eingestellt, Cubbit hat sich auf Geschäftskunden verlegt). Stark ist Graviton

- als Teil der **Aureka Sovereign Suite**, z. B. als Backup-Ziel für Photon,
- für **KMU in DACH**, wegen NIS2 und digitaler Souveränität.

Öffentliche Seite: [aureka.space](https://aureka.space) → `aureka.at/products/space`.

## Offene Grundsatzfragen

1. Wo liegt der Index der Teile, ohne dass er selbst zur einzigen Schwachstelle wird?
2. Wird Guthaben über die Stufen hinweg verrechnet?
3. Kommen die Cloud-Knoten nur von Aureka oder auch von Infomaniak, Hetzner und anderen S3-Anbietern?
4. Wer haftet, wenn man verschlüsselte fremde Daten speichert, die illegal sein könnten (AT/EU, als e.U.)? → früh mit Anwalt klären.
5. Wie wird der Schlüssel wiederhergestellt?

Details und Bezug zum Bedrohungsmodell: [docs/threat-model.md](docs/threat-model.md).

## Vorgehen: von innen nach außen

1. **Bedrohungs- und Vertrauensmodell** (eine Seite) → [docs/threat-model.md](docs/threat-model.md) ← *wir sind hier*
2. **Prototyp nur mit Friends:** verschlüsseln, Erasure Coding, auf 3–5 eigene Knoten verteilen, verbunden über Headscale (löst CGNAT vorerst). Keine Reputation, kein Guthaben, keine Abwehr von Fremden.
3. **Wiederherstellung und Reparatur testen:** Knoten abschalten, Restore und Neuverteilung prüfen. Hier zeigt sich, ob das Konzept trägt.
4. **Wiederverwendung prüfen:** Tahoe-LAFS (Zerlegen + Verteilen), Garage, restic/Kopia als möglicher Unterbau.
5. **Erst danach Cloud, Peoples zuletzt.** Peoples ist die schwierigste Stufe (Audits, Sybil-Angriffe, Fluktuation).

Parallel: Haftungsfrage mit einem Anwalt klären, bevor Peoples konkret wird.

## Repo-Struktur

```
README.md                     Diese Übersicht
docs/threat-model.md          Bedrohungs- und Vertrauensmodell (1 Seite)
docs/architecture-desktop.md  Skizze Desktop-Client (Tauri)
```
