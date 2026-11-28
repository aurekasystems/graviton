# Bedrohungs- und Vertrauensmodell

> Version 0.1, Entwurf. Dieses Dokument legt fest, was Graviton garantiert und gegen wen es schützt. Alle weiteren Entscheidungen müssen sich daran messen lassen.

## 1. Was geschützt wird

| Gut | Schutzziel |
|---|---|
| Dateiinhalte | Vertraulichkeit, Integrität, Wiederherstellbarkeit |
| Metadaten (Namen, Ordnerstruktur, Zeitstempel) | Vertraulichkeit, Integrität |
| Schlüsselmaterial des Nutzers | Vertraulichkeit, Wiederherstellbarkeit |
| Index (welcher Teil liegt wo) | Verfügbarkeit, Integrität; Vertraulichkeit soweit möglich |
| Guthaben / Reputation | Integrität (nicht fälschbar) |

## 2. Garantien

1. **Vertraulichkeit:** Kein Speicherknoten, kein Coordinator und kein Aureka-Mitarbeiter kann Inhalte oder Metadaten lesen. Verschlüsselt wird ausschließlich auf dem Gerät des Nutzers, mit zufälligem Schlüssel pro Datei (keine konvergente Verschlüsselung, damit keine Bestätigungsangriffe „liegt Datei X hier?“ möglich sind).
2. **Integrität:** Jede Manipulation eines Teils wird beim Restore erkannt (authentifizierte Verschlüsselung, Hash-Baum über die Teile).
3. **Wiederherstellbarkeit:** Ein Backup bleibt wiederherstellbar, solange mindestens *k* von *n* Teilen erreichbar sind, und das Verteilschema stellt sicher, dass der **Totalausfall einer beliebigen Stufe** (Friends, Peoples oder Cloud) verkraftet wird.
4. **Unabhängigkeit:** Kein einzelner Anbieter, auch nicht Aureka, kann durch Kontosperre, Insolvenz oder Abschaltung den Zugriff auf Backups verhindern. *(Hängt an offener Frage 1, Index.)*
5. **Nachprüfbarkeit:** Ob ein Knoten seine Teile noch hat, lässt sich per Merkle-Challenge mit Zeitlimit prüfen, auch durch Dritte.

**Nicht garantiert:** Anonymität gegenüber dem Coordinator (er kennt Konten und Knoten-IPs), Verbergen der Gesamtgröße eines Backups, Schutz eines bereits kompromittierten Endgeräts.

## 3. Angreifer und Vertrauensannahmen

| Akteur | Vertrauen | Annahme / Schutz |
|---|---|---|
| **Eigenes Gerät** | Voll vertraut | Ist es kompromittiert (Malware), ist alles verloren, was dort im Klartext liegt. Ausdrücklich außerhalb des Modells, außer: Backups vor dem Befall bleiben unverändert (Versionierung, keine Löschrechte für Teile). |
| **Friends** | Teilweise vertraut | Neugierig, aber kooperativ. Dürfen Teile sehen (verschlüsselt), nie Schlüssel im Ganzen. Können ausfallen oder den Kontakt abbrechen. |
| **Peoples** | Nicht vertraut | Können lügen, Daten löschen, Speicher vortäuschen, sich zu vielen Identitäten aufspalten (Sybil), zusammenarbeiten. Abwehr: Audits, Reputation, Verteilung über viele Knoten und Netze, Begrenzung der Teile pro Knoten/Netz. |
| **Cloud-Anbieter** | Teilweise vertraut | Halten Verfügbarkeit ein, könnten aber Konten sperren, Daten herausgeben (Behörden) oder insolvent werden. Sehen nur Chiffrat. |
| **Coordinator / Aureka** | Teilweise vertraut („honest but curious“) | Führt Guthaben-Register und Vermittlung. Darf keine Inhalte lesen können. Fällt er aus, muss Restore trotzdem möglich sein. Manipulationen am Register müssen durch Signaturen erkennbar sein. |
| **Netzwerk-Angreifer** | Nicht vertraut | Kann mitlesen und stören. Abwehr: Transportverschlüsselung (WireGuard/Headscale im Prototyp), Teile ohnehin verschlüsselt. |
| **Behörden / Rechtsweg** | – | Können Herausgabe von Teilen oder Kontodaten verlangen. Nur Chiffrat herausgebbar. Haftungsfrage offen (siehe 5.4). |

## 4. Bewusst ausgeschlossen (vorerst)

- Schutz vor einem Angreifer, der das Endgerät *und* genug Friends-Anteile des Schlüssels kontrolliert.
- Verkehrsanalyse (wer sichert wann wie viel).
- Globale Angreifer, die gleichzeitig alle drei Stufen kontrollieren.

## 5. Offene Fragen und ihr Bezug zum Modell

1. **Index ohne SPOF:** Garantie 4 hängt daran. Varianten: Index verschlüsselt selbst per Erasure Coding verteilen (wie ein normales Backup) und nur einen kleinen „Root-Pointer“ beim Nutzer + Friends halten; oder Tahoe-LAFS-artige Capabilities. Muss ohne Coordinator auffindbar sein.
2. **Guthaben über Stufen:** Betrifft die Integrität des Registers. Wenn verrechnet wird, steigt der Anreiz für Sybil-Angriffe bei Peoples, um Cloud-Speicher zu „erwirtschaften“.
3. **Cloud nur Aureka oder Drittanbieter (Infomaniak, Hetzner, S3):** Mehrere Anbieter stärken Garantie 4 (keine Abhängigkeit von Aureka), erhöhen aber Integrations- und Vertragsaufwand.
4. **Haftung für fremde verschlüsselte Daten (AT/EU, e.U.):** Betrifft Friends- und vor allem Peoples-Knotenbetreiber und Aureka als Vermittler. Hosting-Privileg (DSA/ECG) prüfen. **Vor Peoples mit Anwalt klären.**
5. **Schlüssel-Wiederherstellung:** Kandidat Shamir *t*-von-*m* bei den Friends. Zielkonflikt: zu niedriges *t* = Friends können kolludieren, zu hohes *t* = Schlüssel bei Kontaktverlust weg. Alternative/Ergänzung: Papier-Recovery-Key, Hardware-Token.

## 6. Konsequenzen für den Friends-Prototyp

- Verschlüsselung und Erasure Coding vollständig auf dem Client.
- Teile auf 3–5 eigene Knoten über Headscale; keine Annahmen über Fremde nötig.
- Index zunächst lokal + als verschlüsseltes Objekt auf den Knoten (erste Annäherung an Frage 1).
- Testfälle direkt aus Abschnitt 2 ableiten: Knoten abschalten, Teile manipulieren, Coordinator weglassen.
