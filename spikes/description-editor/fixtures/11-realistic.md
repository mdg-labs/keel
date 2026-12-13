## Zusammenfassung

Der Import schlägt fehl, wenn die Datei **Umlaute** enthält (z. B. `Größe.csv`).

### Schritte zur Reproduktion

1. Datei `Größe.csv` anlegen
2. Import starten
3. Fehlermeldung lesen:

   ```text
   error: invalid byte sequence at offset 12
   ```

### Akzeptanzkriterien

- [x] Reproduktion dokumentiert
- [ ] Import akzeptiert UTF-8
- [ ] Test für `Größe.csv`

| Fall | Erwartet |
|------|----------|
| UTF-8 | ok |
| Latin-1 | Fehler mit Hinweis |

Siehe [Issue 12](https://example.com/issues/12) und die Notiz unten.  
Zweite Zeile nach hartem Umbruch.

> Hinweis: Das ist eine Beschreibung, wie sie ein Agent schreiben könnte.
