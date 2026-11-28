# Risposta alla revisione tecnica indipendente

- **Revisione ricevuta:** `REVIEW.md`, commit `691917aae6e8a875d2284507754eab4a7fb108f2`.
- **Validazione ricevuta:** `REVIEW_VALIDATION.md`, esito NON APPROVATO; commit validato `be4993cecdfb7e09e59d123ac3a038bb7fbfed7e`.
- **Data della verifica:** 28 novembre 2026.
- **Ambito:** verifica autonoma dei rilievi RV-01–RV-25, correzione dei due blocchi REG-01/RV-02/RV-03, test di regressione.
- **Nota:** questo file non modifica `REVIEW.md` né `REVIEW_VALIDATION.md`. Le correzioni di questo ciclo sono nei commit successivi a `be4993c`; l'identificativo finale è comunicato nel messaggio di consegna.

## Esito sintetico

| ID | Esito della verifica | Stato della correzione |
| --- | --- | --- |
| RV-01 | Confermata | Corretta |
| RV-02 | Confermata | Corretta: attivazione atomica di URL e chiave, con rollback |
| RV-03 | Confermata | Corretta: generazione di connessione e cache legata al profilo |
| RV-04 | Confermata | Corretta con avviso e conferma esplicita |
| RV-05 | Confermata nelle condizioni | Parzialmente corretta |
| RV-06 | Confermata | Corretta |
| RV-07 | Confermata | Parzialmente corretta |
| RV-08 | Parzialmente confermata (rischio potenziale) | Mitigata |
| RV-09 | Parzialmente confermata (rischio potenziale) | Mitigata |
| RV-10 | Parzialmente confermata | Parzialmente corretta |
| RV-11 | Confermata il percorso, impatto non misurato | Rinviata a una misurazione dedicata |
| RV-12 | Confermata | Corretta |
| RV-13 | Confermata | Corretta |
| RV-14 | Confermata | Corretta |
| RV-15 | Parzialmente confermata | Parzialmente corretta |
| RV-16 | Confermata | Parzialmente corretta |
| RV-17 | Confermata | Corretta nel workflow, non ancora provata in release reale |
| RV-18 | Parzialmente confermata (rischio potenziale) | Mitigata |
| RV-19 | Confermata | Corretta |
| RV-20 | Confermata | Corretta |
| RV-21 | Confermata | Corretta |
| RV-22 | Confermata | Corretta |
| RV-23 | Parzialmente confermata (facoltativa) | Parzialmente corretta |
| RV-24 | Confermata | Corretta |
| RV-25 | Confermata | Accettata e documentata; monitoraggio aperto |

Nessun rilievo è stato dichiarato corretto senza una verifica del codice o un test. Le correzioni che avrebbero richiesto un cambio sostanziale di architettura o di formato di storage non sono state applicate senza approvazione.

## Aggiornamento post-validazione

La validazione `REVIEW_VALIDATION.md` ha bloccato il rilascio per due problemi. In questo ciclo sono stati corretti entrambi senza cambiare il formato di storage delle credenziali:

- **REG-01:** `openServer` non è più un hook condizionale; la vista principale viene montata e testata dopo bootstrap e dopo il completamento del wizard.
- **RV-02:** URL, chiave e impostazioni vengono attivati da un unico comando backend `save_connection`, che valida l'URL prima di scrivere la chiave, salva prima la credenziale e ripristina la precedente se la persistenza delle impostazioni fallisce. Il controllo aggiornamenti non salva più la connessione.
- **RV-03/RV-06:** ogni cambio di URL o chiave incrementa una generazione di connessione persistita e svuota la cache. Upload, delete e sync catturano la generazione e scartano i risultati se nel frattempo la connessione è cambiata. Le voci legacy o di altri server vengono scartate; il backend verifica che gli ID da cancellare appartengano alla cache corrente e la UI non consente selezioni miste.

La chiave resta globale, ma l'attivazione è coerente e le operazioni non possono più leggere metà configurazione. Un archivio credenziali per profilo con migrazione non è necessario per chiudere il blocco e resta un'evoluzione futura.

### REG-01 — Vista principale vuota e React #310

- **Esito:** confermata e riprodotta sulla build di produzione: `#root` vuoto, eccezione React `#310`.
- **Causa:** `openServer` era un `useCallback` dichiarato dopo i ritorni condizionali per caricamento, errore e wizard. Il primo render non lo eseguiva; il passaggio alla vista principale aggiungeva un hook e violava l'ordine degli hook.
- **Correzione:** `openServer` è ora un normale handler asincrono, non un hook condizionale.
- **File:** `src/App.tsx`.
- **Test:** `src/App.test.tsx` monta `App` e verifica la transizione bootstrap → vista principale e wizard → vista principale; smoke test Chrome sulla build di produzione senza eccezioni.
- **Aperti:** nessuno per questo blocco.

## Dettaglio per identificativo

### RV-01 — Chiave API inoltrata oltre l'origine

- **Esito:** confermata. Verificato nel sorgente di `reqwest 0.12.28` che la policy predefinita segue i redirect e rimuove solo `Authorization`, `Cookie`, `Proxy-Authorization` e `WWW-Authenticate`; `apikey` non è nella lista.
- **Decisione:** disabilitare i redirect per tutte le chiamate API autenticate. Non è stato introdotto un seguito selettivo: un redirect API richiede ora l'URL canonico.
- **Correzioni:** `client()` usa `redirect::Policy::none()`; gli status `3xx` producono il codice `redirect`; aggiunta la traduzione utente.
- **File:** `src-tauri/src/gokapi.rs`, `src/i18n.ts`.
- **Test:** test Rust `treats_redirects_as_errors`; verifica statica del sorgente della dipendenza; `cargo test` e `cargo clippy`.
- **Aperti:** non è stato eseguito un test dinamico con un server che risponde `302`; il comportamento è coperto dal codice e dal test di mapping.

### RV-02 — Cambio server e chiave globale

- **Esito:** confermata. La validazione ha riprodotto il rischio: il comando Rust non riceveva prova della sostituzione della chiave e le due scritture separate potevano disallineare URL e credenziale.
- **Decisione:** chiudere il blocco senza cambiare il formato di storage delle credenziali. Un unico comando backend `save_connection` applica impostazioni e chiave insieme; non è stato introdotto un archivio multi-profilo.
- **Correzioni:**
  - l'URL viene validato prima di qualsiasi scrittura della chiave;
  - un cambio URL richiede una nuova chiave, e un'app senza alcuna chiave non può salvare una connessione vuota;
  - la chiave viene salvata prima delle impostazioni; se la scrittura delle impostazioni fallisce, vengono ripristinate impostazioni e chiave precedenti;
  - ogni cambio di URL o chiave incrementa la generazione di connessione e svuota la cache Sent;
  - il pulsante «Controlla aggiornamenti» non salva più impostazioni o chiave e ha un esito separato.
- **File:** `src-tauri/src/commands.rs`, `src-tauri/src/credentials.rs`, `src-tauri/src/state.rs`, `src-tauri/src/lib.rs`, `src/App.tsx`, `src/components/SettingsDialog.tsx`, `src/components/Wizard.tsx`, `src/api.ts`, `src/types.ts`.
- **Test:** test Rust `restores_settings_when_the_write_fails`; smoke test desktop con `save_connection` su impostazioni invariate, URL invalido e cambio URL senza chiave (`invalid_url`, `key_required`, nessuna modifica); test App per bootstrap/wizard.
- **Aperti:** la chiave resta globale. Un archivio per profilo con migrazione è un'evoluzione futura, non necessaria per la coerenza richiesta; un ipotetico fallimento del ripristino della chiave viene comunque segnalato.

### RV-03 — Cancellazione non vincolata al profilo mostrato

- **Esito:** confermata. La validazione ha evidenziato che il solo confronto URL non copriva il cambio di chiave, le voci legacy, le selezioni miste e i completamenti tardivi.
- **Decisione:** introdurre una generazione di connessione e legare cache, upload, delete e sync alla stessa generazione; scartare le voci non verificabili.
- **Correzioni:**
  - `HistoryEntry` include `serverUrl` e `connectionRevision`; `Bootstrap` espone la generazione corrente;
  - all'avvio vengono scartate le voci legacy, quelle di un altro server o di una generazione precedente; la generazione è persistita nelle impostazioni e un `historySchema` forza una pulizia una tantum delle cache pre-identità;
  - upload, delete e sync catturano la generazione, verificano che gli ID appartengano alla cache corrente e scartano i risultati se la connessione cambia;
  - un upload che termina dopo un cambio connessione restituisce `stale_connection` e non inserisce la riga nella nuova cache;
  - il backend rifiuta ID non presenti nello storico corrente (`stale_profile`);
  - la UI filtra le voci per generazione/server e non consente selezioni miste o legacy;
  - la selezione multipla usa il server delle righe selezionate.
- **File:** `src-tauri/src/state.rs`, `src-tauri/src/commands.rs`, `src-tauri/src/gokapi.rs`, `src/App.tsx`, `src/api.ts`, `src/types.ts`, `src/history.ts`, `src/components/HistoryList.tsx`.
- **Test:** test Rust `rejects_operations_from_a_previous_connection`, `drops_legacy_or_other_server_entries_on_startup`, `drops_pre_identity_cache_once`, `discards_a_sync_snapshot_after_a_mutation`; test frontend `currentHistory`; smoke test desktop con upload, `stale_profile` e delete corretto.
- **Aperti:** le voci storiche legacy vengono scartate invece di essere migrate; un archivio per profilo non è stato introdotto.

### RV-04 — HTTP in chiaro senza consenso

- **Esito:** confermata.
- **Decisione:** non bloccare HTTP perché può essere necessario per un server locale o di sviluppo; richiedere una conferma esplicita e mostrare un avviso permanente.
- **Correzioni:** avviso nelle impostazioni e nel wizard; conferma asincrona prima di verifica e salvataggio di un URL `http://`.
- **File:** `src/components/Wizard.tsx`, `src/components/SettingsDialog.tsx`, `src/i18n.ts`, `src/url.ts`, `src/url.test.ts`.
- **Test:** test unitari `isInsecureHttp`; build TypeScript.
- **Aperti:** la scelta di consentire HTTP resta cosciente; HTTPS non è imposto.

### RV-05 — Fallback della chiave e precedenza delle fonti

- **Esito:** confermata nelle condizioni descritte; nessuna esposizione osservata.
- **Decisione:** correggere i difetti locali senza cambiare il formato in chiaro del fallback (la cifratura nativa richiederebbe una scelta architetturale).
- **Correzioni:**
  - scrittura atomica tramite file temporaneo e rename;
  - permessi `0600` anche su un file esistente in Unix;
  - rimozione del file temporaneo in caso di errore;
  - errore di pulizia del fallback registrato invece di essere ignorato;
  - test dei permessi e della scrittura atomica.
- **File:** `src-tauri/src/credentials.rs`, `src-tauri/src/commands.rs`.
- **Test:** test Rust `saves_the_fallback_key_atomically`.
- **Aperti:** il fallback resta in chiaro; se il keyring perde la voce, un file residuo può tornare attivo. La precedenza a fonte unica e la cifratura del fallback richiedono una decisione architetturale.

### RV-06 — Refresh che sovrascrive upload o delete

- **Esito:** confermata.
- **Decisione:** serializzare i refresh nel renderer e proteggere la cache backend con una revisione monotona; i risultati obsoleti vengono scartati.
- **Correzioni:**
  - un solo sync in volo con accodamento dell'ultima richiesta;
  - generazione locale incrementata da upload/delete/bootstrap;
  - `replace_history_if_unchanged` in Rust verifica sia la revisione dello storico sia la generazione di connessione;
  - upload/delete incrementano la revisione e verificano la generazione al completamento;
  - in caso di scarto, il frontend riceve la cache corrente e riprogramma il refresh.
- **File:** `src/App.tsx`, `src-tauri/src/commands.rs`, `src-tauri/src/state.rs`.
- **Test:** test Rust `discards_a_sync_snapshot_after_a_mutation`, `rejects_operations_from_a_previous_connection`; test App per la transizione di bootstrap.
- **Aperti:** il fetch della lista e quello dei log restano due richieste separate; il commit backend è protetto, ma la latenza dei log non è stata ridotta (vedi RV-11).

### RV-07 — File temporanei e collisioni clipboard

- **Esito:** confermata.
- **Decisione:** correggere ownership, unicità e pulizia senza cambiare il flusso di upload.
- **Correzioni:**
  - directory di lavoro dedicata sotto il temp OS, con permessi `0700` su Unix;
  - nomi clipboard con timestamp e suffisso UUID;
  - registro backend dei percorsi temporanei;
  - cleanup all'avvio della directory di lavoro;
  - cleanup dei file temporanei nell'upload e alla cancellazione di elementi ancora in coda;
  - `discard_temp` rimuove solo percorsi registrati dal backend.
- **File:** `src-tauri/src/zip.rs`, `src-tauri/src/commands.rs`, `src-tauri/src/state.rs`, `src-tauri/src/lib.rs`, `src/api.ts`, `src/App.tsx`.
- **Test:** smoke test desktop che conferma che `discard_temp` non elimina un file arbitrario e che un upload con flag `temporary` non elimina il file sorgente; test di build.
- **Aperti:** residui da crash vengono rimossi al riavvio; l'annullamento durante la copia della singola voce ZIP non è istantaneo.

### RV-08 — Superficie IPC e capability

- **Esito:** parzialmente confermata: il rischio è reale in caso di renderer compromesso, ma non è stata osservata una compromissione.
- **Decisione:** ridurre la superficie senza introdurre un nuovo protocollo di selezione file.
- **Correzioni:**
  - rimosso il plugin frontend `opener` e la capability `opener:default`;
  - `open_portal` continua a usare il comando Rust limitato all'URL salvato;
  - la cancellazione dei temporanei richiede ownership backend;
  - il flag `temporary` del renderer non basta più a eliminare un percorso arbitrario.
- **File:** `src-tauri/src/lib.rs`, `src-tauri/src/commands.rs`, `src-tauri/src/state.rs`, `src-tauri/Cargo.toml`, `package.json`, `src-tauri/capabilities/default.json`.
- **Test:** smoke test desktop descritto in RV-07; build e clippy.
- **Aperti:** upload e archivi accettano ancora percorsi scelti dal renderer; un token di selezione emesso dal backend richiede una modifica architetturale.

### RV-09 — Esito ambiguo di un upload

- **Esito:** parzialmente confermata: i punti di interruzione sono reali, ma non è stato osservato un duplicato.
- **Decisione:** non introdurre idempotenza o riconciliazione server-side non supportata da Gokapi; aggiungere una riconciliazione locale dopo ogni fallimento.
- **Correzioni:** dopo un upload fallito o cancellato viene richiesto un sync della lista Sent; un upload arrivato al server ma con risposta persa viene quindi recuperato.
- **File:** `src/App.tsx`.
- **Test:** build TypeScript; smoke test di upload/delete.
- **Aperti:** non esiste uno stato UI “esito remoto non confermato” né un identificatore idempotente; un retry manuale può ancora creare un duplicato.

### RV-10 — Persistenza e cache divergenti

- **Esito:** parzialmente confermata.
- **Decisione:** correggere i casi a basso rischio senza cambiare il formato di storage o trasformare ogni errore di cache in un errore remoto.
- **Correzioni:** le impostazioni vengono ripristinate in memoria se il salvataggio fallisce; letture mancanti, illeggibili o JSON corrotto vengono registrate invece di essere ignorate; la cache viene svuotata al cambio server.
- **File:** `src-tauri/src/state.rs`, `src-tauri/src/commands.rs`.
- **Test:** test Rust `discards_a_sync_snapshot_after_a_mutation`; build.
- **Aperti:** gli errori di scrittura di `history.json` sono ancora solo su stderr; il limite di 100 voci si applica agli upload ma non al sync completo; manca un indicatore UI dell'ultimo sync riuscito.

### RV-11 — Costo del refresh dei log

- **Esito:** confermata la struttura della chiamata; l'impatto prestazionale non è stato misurato.
- **Decisione:** non introdurre una cache incrementale senza una misurazione del volume reale e senza gestire rotazione e timestamp uguali. Non è una modifica compatibile a basso rischio.
- **Correzioni:** nessuna in questa iterazione.
- **File:** nessuno.
- **Test:** nessuno specifico.
- **Aperti:** client HTTP non riusato, `/api/logs/get` richiesto con `timestamp: 0`, risposte senza limite applicativo, delete multiplo sequenziale.

### RV-12 — ZIP incompleti o file speciali

- **Esito:** confermata.
- **Decisione:** correggere errori di enumerazione, tipi non regolari e ZIP64.
- **Correzioni:** propagazione degli errori di `read_dir`; rifiuto di file non regolari; `large_file(true)` per le voci ZIP; test symlink su Unix.
- **File:** `src-tauri/src/zip.rs`.
- **Test:** test Rust ZIP esistenti, test `rejects_symlinks_inside_a_folder` (Unix/CI), `cargo test`.
- **Aperti:** non è stato creato un archivio reale oltre 4 GiB; ZIP64 è verificato a livello di opzione e build.

### RV-13 — Limite multipart ed errore Gokapi

- **Esito:** confermata.
- **Decisione:** mantenere il controllo locale come soglia rapida, ma riconoscere l'errore strutturato del server.
- **Correzioni:** `ErrorCode 9` (`FileTooLarge`) viene mappato a `file_too_large`; gli status `3xx` sono `redirect`; i dettagli grezzi non vengono più esposti.
- **File:** `src-tauri/src/gokapi.rs`, `src/i18n.ts`.
- **Test:** test Rust `maps_gokapi_file_too_large_without_exposing_the_body`, `treats_redirects_as_errors`.
- **Aperti:** l'overhead multipart non è detratto dal limite locale; il server resta l'autorità finale.

### RV-14 — “Mai scaricato” con conteggio positivo

- **Esito:** confermata.
- **Decisione:** distinguere i tre stati: timestamp noto, mai scaricato, timestamp non disponibile.
- **Correzioni:** nuova funzione `lastDownloadState`; UI aggiornata; traduzioni IT/EN.
- **File:** `src/history.ts`, `src/history.test.ts`, `src/components/HistoryList.tsx`, `src/i18n.ts`.
- **Test:** test Vitest `lastDownloadState`.
- **Aperti:** la UI non distingue permesso mancante, log ruotati e formato non interpretato; mostra lo stato “non disponibile”.

### RV-15 — Validazione e diagnostica non uniformi

- **Esito:** parzialmente confermata.
- **Decisione:** correggere i casi concreti a basso rischio; rimandare la revisione del modello di errore del bulk delete e l'indicatore dell'ultimo sync.
- **Correzioni:**
  - limite numerico intero e massimo applicato nella UI e nel comando Rust;
  - errori di picker, appunti e apertura portale mostrati separatamente;
  - `pasteEmpty` non viene più usato per gli errori di encoding;
  - il bulk delete usa il server delle righe selezionate.
- **File:** `src/numbers.ts`, `src/numbers.test.ts`, `src/App.tsx`, `src/components/SettingsDialog.tsx`, `src/components/Wizard.tsx`, `src/i18n.ts`, `src-tauri/src/commands.rs`.
- **Test:** test `clampUploadLimit`, build, test Rust.
- **Aperti:** il bulk delete restituisce ancora solo i nomi falliti senza codice; manca l'età dell'ultimo sync riuscito.

### RV-16 — Copertura dei flussi principali

- **Esito:** confermata.
- **Decisione:** aggiungere test mirati alle correzioni effettuate, senza introdurre un framework UI o un server Gokapi di test in questa iterazione.
- **Correzioni:** nuovi test Rust per redirect, file-too-large, profilo stale, revisione cache, credenziali, ZIP e symlink; nuovi test Vitest per history, numeri e URL.
- **File:** `src-tauri/src/{gokapi,commands,state,credentials,zip}.rs`, `src/{history,numbers,url}.test.ts`, `src/{history,numbers,url}.ts`, `.github/workflows/ci.yml`.
- **Test:** 21 test frontend in 8 file; 19 test Rust (il test symlink è Unix-only e viene eseguito in CI Linux).
- **Aperti:** nessun test React di interazione, nessun contratto con un Gokapi locale, nessun test nativo multipiattaforma.

### RV-17 — Manifest e release incompleti

- **Esito:** confermata; la simulazione con firme fittizie ha riprodotto il difetto.
- **Decisione:** aggiungere validazioni al workflow senza tentare una release reale.
- **Correzioni:**
  - il job `prepare` confronta il tag con `package.json`, `Cargo.toml` e `tauri.conf.json`;
  - il manifest richiede tutte le piattaforme updater previste;
  - ogni firma deve avere un asset corrispondente e non vuoto;
  - sono richiesti gli asset Windows, Linux AppImage/deb e macOS app/dmg.
- **File:** `.github/workflows/release.yml`.
- **Test:** parsing YAML; simulazione Python del manifest con asset completi (12 chiavi generate) e con asset macOS mancante (rifiuto); nessuna release reale.
- **Aperti:** la verifica crittografica esplicita delle firme prima della pubblicazione e una prova end-to-end del workflow non sono state eseguite.

### RV-18 — Azioni CI/release non fissate

- **Esito:** parzialmente confermata: è un rischio di supply chain, non una compromissione osservata.
- **Decisione:** fissare le azioni a SHA e limitare i permessi per job; le protezioni dei tag e degli ambienti GitHub non sono modificabili dal repository.
- **Correzioni:**
  - `actions/checkout`, `actions/setup-node`, `dtolnay/rust-toolchain`, `swatinem/rust-cache` e `tauri-apps/tauri-action` usano SHA verificati;
  - permessi globali `contents: read`, con `contents: write` solo nei job prepare/release/manifest;
  - il job di packaging resta l'unico a ricevere la chiave di firma.
- **File:** `.github/workflows/ci.yml`, `.github/workflows/release.yml`.
- **Test:** parsing YAML; nessuna esecuzione CI locale.
- **Aperti:** protezione dei tag, environment con secret e revisione periodica degli SHA restano attività del repository GitHub.

### RV-19 — Advisory npm nel tooling di test

- **Esito:** confermata.
- **Decisione:** aggiornare Vitest alla major corretta e verificare la compatibilità con Vite 6.
- **Correzioni:** Vitest `5.1.2`; package-lock aggiornato; test esistenti e nuovi eseguiti.
- **File:** `package.json`, `package-lock.json`.
- **Test:** `npm test` (21 test), `npm run build`, `npm audit` completo (0 vulnerabilità).
- **Aperti:** la major di Vitest va mantenuta aggiornata in futuro; nessun problema rilevato.

### RV-20 — Minimo Rust incompatibile

- **Esito:** confermata: Tauri 2.12.7 e tauri-build 2.7.6 dichiarano Rust 1.90.
- **Decisione:** dichiarare il minimo reale e rendere la CI riproducibile.
- **Correzioni:** `rust-version = "1.90"`; CI usa `--locked` per clippy/test; README e documentazione aggiornati.
- **File:** `src-tauri/Cargo.toml`, `.github/workflows/ci.yml`, `README.md`, `docs/ARCHITECTURE.md`, `docs/TECHNICAL_REVIEW.md`.
- **Test:** build/test con Rust 1.100.0; CI non eseguita localmente.
- **Aperti:** la CI non prova ancora il minimo 1.90 con un toolchain dedicato.

### RV-21 — Dettagli HTTP in diagnostica

- **Esito:** confermata.
- **Decisione:** non passare body grezzi o URL non validi a IPC/stderr; conservare solo status e codice API.
- **Correzioni:** `map_status` costruisce un dettaglio `HTTP <status> (Gokapi error <codice>)`; il risultato upload non include il body; l'URL di download non viene più riportato nell'errore.
- **File:** `src-tauri/src/gokapi.rs`.
- **Test:** test Rust sul body contenente un valore sensibile fittizio; verifica che non compaia nel dettaglio.
- **Aperti:** alcuni errori `reqwest` possono includere l'URL della richiesta; non contengono la chiave, ma una redazione completa richiederebbe un modello di errore più ampio.

### RV-22 — Documentazione e privacy

- **Esito:** confermata.
- **Decisione:** allineare i documenti al comportamento reale; non aggiungere un reset delle credenziali non richiesto.
- **Correzioni:** il controllo aggiornamenti è descritto come all'avvio e su richiesta, non ogni 24 ore; il manifest non è descritto come firmato; la privacy menziona il contatto con GitHub; lo smoke test non presuppone più un reset inesistente.
- **File:** `README.md`, `docs/ARCHITECTURE.md`, `docs/TECHNICAL_REVIEW.md`, `CHANGELOG.md`.
- **Test:** verifica dei link e revisione testuale.
- **Aperti:** un eventuale reset utente richiederebbe una nuova funzione e una decisione di prodotto.

### RV-23 — Navigazione e manutenibilità del frontend

- **Esito:** parzialmente confermata; gli elementi sono migliorativi/facoltativi.
- **Decisione:** applicare solo i miglioramenti a basso rischio; non rifattorizzare `App.tsx` né introdurre un componente dialog completo in questa iterazione.
- **Correzioni:** `document.documentElement.lang` segue la lingua; il toast ha `role="status"` e `aria-live="polite"`.
- **File:** `src/App.tsx`.
- **Test:** build TypeScript; nessun test con tecnologia assistiva.
- **Aperti:** focus trap/ripristino delle modali e separazione di coda/sync in moduli dedicati.

### RV-24 — Advisory RustSec su `zip`

- **Esito:** confermata sul lockfile; il percorso di estrazione non è usato dal runtime.
- **Decisione:** aggiornare la dipendenza diretta a una versione corretta e verificare la compatibilità.
- **Correzioni:** `zip` aggiornato da `2.6.1` a `9.9.0`; adattato il test che legge i nomi delle voci; `large_file(true)` continua a essere usato.
- **File:** `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock`, `src-tauri/src/zip.rs`.
- **Test:** `cargo test`; `cargo audit` non riporta più advisory `zip` (0 vulnerabilità, 6 warning di manutenzione).
- **Aperti:** non è stato creato un archivio reale oltre 4 GiB; la compatibilità con ZIP generati da versioni precedenti è coperta dai test esistenti.

### RV-25 — Avvisi RustSec di manutenzione/correttezza

- **Esito:** confermata.
- **Decisione:** non sostituire `chrono` né lo stack GTK/WebKit in questa iterazione: sono dipendenze dirette/transitive con impatto non dimostrato e la sostituzione è un refactoring ampio.
- **Correzioni:** nessuna nel codice; rischio documentato e monitorato.
- **File:** `docs/TECHNICAL_REVIEW.md`, `REVIEW_RESPONSE.md`.
- **Test:** `cargo audit` (0 vulnerabilità, 6 warning: chrono, proc-macro-error, zbus_names, zvariant, zvariant_derive, glib).
- **Aperti:** monitorare gli aggiornamenti dello stack Tauri/GTK e pianificare la sostituzione di `chrono` se necessario.

## Test eseguiti dopo le correzioni

Ambiente: Windows x64, Node 26.13.1, npm 12.2.3, Rust 1.100.0, Cargo 1.100.0, Tauri CLI 2.12.6.

| Verifica | Esito |
| --- | --- |
| `npm test` | 8 file, 21 test superati (incluso mount di `App` e transizione wizard) |
| `npm run build` | TypeScript e Vite superati |
| `npm audit` | 0 vulnerabilità (produzione e sviluppo) |
| `cargo fmt -- --check` | superato |
| `cargo test` | 19 test superati (test symlink escluso su Windows, eseguito in CI Linux) |
| `cargo clippy --all-targets -- -D warnings` | superato |
| `cargo audit` | 0 vulnerabilità; 6 warning di manutenzione/unsoundness |
| YAML workflow | parsing riuscito |
| Simulazione manifest release | asset completi accettati; asset macOS mancante rifiutato |
| Smoke test browser di produzione | vista principale renderizzata, nessuna eccezione React |
| Smoke test desktop | upload, `stale_profile`, delete corretto, `save_connection` e file temporaneo arbitrario non eliminato |
| `git diff --check` | superato |

## Modifiche architetturali non effettuate in attesa di approvazione

1. **Archivio credenziali per profilo** (RV-02/RV-03): la connessione è ora attivata atomicamente e le operazioni sono legate alla generazione, quindi il blocco è chiuso senza cambiare il formato. Un archivio multi-profilo con migrazione resta un'evoluzione futura.
2. **Raccolta incrementale dei log** (RV-11): richiede una cache dei timestamp per profilo, gestione della rotazione e una misurazione del carico; non è stata implementata senza dati.
3. **Sostituzione di dipendenze non mantenute** (RV-25): la sostituzione di `chrono` e dello stack GTK/WebKit è un intervento ampio e potenzialmente incompatibile; resta monitorata.

## Stato finale

Le correzioni non modificano i requisiti funzionali esistenti e non cambiano il formato delle credenziali. Le voci di cronologia aggiungono in modo retrocompatibile `serverUrl` e `connectionRevision`; le voci legacy vengono scartate al primo avvio dopo l'aggiornamento. Le correzioni sono contenute nei commit successivi a `be4993c`; non è stato effettuato push, tag o release.
