# Risposta alla revisione tecnica indipendente

- **Revisione ricevuta:** `REVIEW.md`, commit `691917aae6e8a875d2284507754eab4a7fb108f2`.
- **Validazione ricevuta:** `REVIEW_VALIDATION.md`, esito NON APPROVATO; commit validato `be4993cecdfb7e09e59d123ac3a038bb7fbfed7e`.
- **Arbitrato ricevuto:** `REVIEW_ARBITRATION.md`, decisione NON APPROVATO su `ca438cf`; piano approvato dall'utente in data 28 novembre 2026.
- **Data della verifica:** 29 novembre 2026.
- **Ambito:** verifica autonoma dei rilievi RV-01–RV-25, arbitrato REG-01/RV-02/RV-03/RV-06, migrazione approvata, correzioni bulk/autostart e test di regressione.
- **Nota:** questo file non modifica `REVIEW.md`, `REVIEW_VALIDATION.md` né `REVIEW_ARBITRATION.md`. Le correzioni di questo ciclo sono nei commit successivi a `ca438cf`; l'identificativo finale è comunicato nel messaggio di consegna.

## Esito sintetico

| ID | Esito della verifica | Stato della correzione |
| --- | --- | --- |
| RV-01 | Confermata | Corretta |
| RV-02 | Confermata | Corretta con connection-v2 e snapshot unico |
| RV-03 | Confermata | Corretta con identità end-to-end e storico V2 |
| RV-04 | Confermata | Corretta con avviso e conferma esplicita |
| RV-05 | Confermata nelle condizioni | Parzialmente corretta |
| RV-06 | Confermata | Corretta: risultati etichettati con l'identità d'origine |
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

## Implementazione dell'arbitrato approvato

Il piano in `REVIEW_ARBITRATION.md` è stato approvato dall'utente ed è stato implementato senza introdurre un gestore multi-profilo. La soluzione mantiene una sola connessione attiva e la associa in modo indivisibile alla credenziale.

- **Connessione V2:** `connection-v2.json` contiene preferenze, URL normalizzato, revisione UUID e riferimento `{source, slot}`; non contiene mai la chiave.
- **Credenziali a slot:** il record in keyring o file contiene chiave, URL e revisione insieme. Il keyring è preferito; il fallback file è scritto solo con consenso e senza richiedere la cancellazione di alcuna voce keyring. I nomi V2 sono distinti dai nomi legacy.
- **Snapshot unico:** `AppState` detiene un `ConnectionSnapshot` immutabile con URL, chiave, fonte/slot e preferenze. `bootstrap`, upload, delete e sync non leggono URL e chiave separatamente: ammettono lo snapshot confrontando l'identità attesa.
- **Commit atomico:** la rotazione prepara lo slot inattivo, verifica la rilettura esatta, sostituisce il manifesto e solo allora pubblica memoria/cache. Prima del commit resta attiva la connessione precedente; dopo la sostituzione del manifesto la nuova connessione è attiva anche dopo un riavvio.
- **Migrazione conservativa:** senza manifesto V2 valido l'app non usa la chiave globale né `history.json`. Le preferenze legacy precompilano il wizard; l'utente riconferma l'URL e reinserisce la chiave una volta. I file legacy restano intatti.
- **Storico V2:** `history-v2.json` è etichettato con l'identità dell'intera lista, anche vuota. Le scritture tardive o di identità diversa non possono pubblicare righe nella connessione attiva.
- **Intento end-to-end:** picker, appunti, prompt ZIP, coda, upload, conferme delete e sync trasportano `{serverUrl, connectionRevision}`. Le risposte sono etichettate con l'identità d'origine e la UI le applica solo se coincidono con la vista corrente.
- **Bulk delete:** ogni ID riceve uno stato disgiunto (`deleted`, `alreadyAbsent`, `failed`, `notAttempted`). La UI conta i gruppi restituiti e non deduce i successi.
- **Autostart:** il commit Rust viene applicato prima; il plugin viene tentato separatato e un suo errore produce un avviso senza lasciare la vecchia vista né ripetere il salvataggio.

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

- **Esito:** confermata dall'arbitrato. `save_connection` serializzava le scritture, ma i lettori potevano ancora acquisire URL, chiave e revisione in momenti diversi; il formato globale non provava l'associazione tra URL e chiave.
- **Decisione:** implementare il piano approvato: una sola connessione attiva con identità `{serverUrl, connectionRevision}` e snapshot unico in Rust, senza gestore multi-profilo.
- **Correzioni:**
  - `connection-v2.json` è l'autorità per preferenze, URL e revisione UUID;
  - la chiave è memorizzata in uno slot keyring/file e il record contiene anche URL e revisione;
  - `save_connection` valida l'URL, prepara lo slot inattivo, verifica la rilettura, sostituisce atomicamente il manifesto e pubblica il snapshot;
  - la sostituzione del manifest è il punto di commit: prima resta attiva A, dopo è attiva B anche dopo un riavvio;
  - il fallback file non richiede lettura o cancellazione keyring;
  - le preferenze-only mantengono identità, credenziale e cache;
  - «Controlla aggiornamenti» non salva la connessione.
- **File:** `src-tauri/src/{commands,state,credentials}.rs`, `src-tauri/src/lib.rs`, `src/App.tsx`, `src/components/{Wizard,SettingsDialog}.tsx`, `src/api.ts`, `src/types.ts`.
- **Test:** `prepares_file_fallback_without_consentless_keyring_access`, `rejects_a_retry_after_the_connection_has_changed`, `preferences_preserve_identity_and_credential`, `a_committed_connection_survives_reopening_the_state`; App test bootstrap/wizard e autostart.
- **Aperti:** un eventuale errore di filesystem dopo la sostituzione del manifest non può essere annullato remotamente; al riavvio la connessione pubblicata è quella attiva.

### RV-03 — Cancellazione non vincolata al profilo mostrato

- **Esito:** confermata dall'arbitrato. Il confronto URL non distingueva account sullo stesso server, e i risultati tardivi potevano modificare la cache o la vista della nuova connessione.
- **Decisione:** trasportare l'identità completa dall'intento utente fino al risultato, rendendola obbligatoria in IPC e React.
- **Correzioni:**
  - `UploadJob`, delete e sync richiedono `connectionRevision`;
  - picker, appunti, prompt ZIP e coda catturano l'identità prima delle operazioni asincrone;
  - la conferma delete usa l'identità copiata prima del dialogo, non quella corrente;
  - il backend ammette un `ConnectionSnapshot` unico e verifica gli ID nella cache prima del primo HTTP;
  - upload, delete e sync restituiscono risultati etichettati con l'identità d'origine e `stale` se non è più attiva;
  - `history-v2.json` è accettato solo se la sua identità combacia con la connessione attiva;
  - `HistoryList` viene rimontato per revisione, quindi le selezioni vecchie non sopravvivono e le selezioni miste sono impossibili.
- **File:** `src-tauri/src/{commands,state,gokapi}.rs`, `src/{api,types,history}.ts`, `src/App.tsx`, `src/components/{HistoryList,UploadQueue}.tsx`, `src/App.test.tsx`, `src/history.test.ts`.
- **Test:** Rust `accepts_only_the_record_and_history_of_the_active_identity`, `rejects_a_retry_after_the_connection_has_changed`; frontend stale sync/delete e `currentHistory`.
- **Aperti:** un upload già ammesso su A può aver avuto effetto remoto su A; il risultato non viene attribuito a B né compensato su B.

### RV-04 — HTTP in chiaro senza consenso

- **Esito:** confermata.
- **Decisione:** non bloccare HTTP perché può essere necessario per un server locale o di sviluppo; richiedere una conferma esplicita e mostrare un avviso permanente.
- **Correzioni:** avviso nelle impostazioni e nel wizard; conferma asincrona prima di verifica e salvataggio di un URL `http://`.
- **File:** `src/components/Wizard.tsx`, `src/components/SettingsDialog.tsx`, `src/i18n.ts`, `src/url.ts`, `src/url.test.ts`.
- **Test:** test unitari `isInsecureHttp`; build TypeScript.
- **Aperti:** la scelta di consentire HTTP resta cosciente; HTTPS non è imposto.

### RV-05 — Fallback della chiave e precedenza delle fonti

- **Esito:** confermata; l'arbitrato ha inoltre accertato che il fallback precedente poteva richiedere l'accesso al keyring anche solo per cancellare una voce inesistente.
- **Decisione:** mantenere il fallback file previo consenso, ma renderlo uno slot V2 esplicito e indipendente dal keyring.
- **Correzioni:**
  - il record fallback contiene chiave, URL e revisione ed è scritto in modo atomico con permessi `0600` su Unix;
  - il fallback non richiede lettura o cancellazione di voci keyring;
  - la fonte attiva è indicata solo dal manifesto V2, quindi un vecchio file/keyring globale non può tornare attivo;
  - i nomi V2 sono distinti dai file legacy.
- **File:** `src-tauri/src/credentials.rs`, `src-tauri/src/commands.rs`, `src-tauri/src/state.rs`.
- **Test:** `writes_and_rereads_a_file_record_exactly`, `simulates_an_unavailable_keyring_without_touching_files`, `prepares_file_fallback_without_consentless_keyring_access`.
- **Aperti:** il fallback resta in chiaro su disco; la cifratura nativa resta un'evoluzione futura.

### RV-06 — Refresh che sovrascrive upload o delete

- **Esito:** confermata. L'arbitrato ha chiarito che la revisione proteggeva un risultato solo se l'identità d'origine era quella giusta.
- **Decisione:** conservare la serializzazione dei refresh e aggiungere l'identità della connessione sia al comando sia alla risposta.
- **Correzioni:**
  - un solo sync in volo con accodamento dell'ultima richiesta;
  - `sync_history` riceve la revisione attesa e ammette uno snapshot unico;
  - `replace_history_if_current` verifica revisione mutazioni e identità connessione;
  - un risultato non applicabile restituisce `history: null`, `logsAvailable: null` e `stale: true`, mai lo storico della connessione nuova;
  - la UI applica lista vuota, warning e toast solo se la vista corrente combacia con l'identità della richiesta.
- **File:** `src/App.tsx`, `src-tauri/src/{commands,state}.rs`, `src/api.ts`, `src/types.ts`, `src/App.test.tsx`.
- **Test:** `accepts_only_the_record_and_history_of_the_active_identity`; App test che mantiene la history quando sync è stale.
- **Aperti:** il fetch della lista e quello dei log restano due richieste separate; la latenza dei log non è stata ridotta (vedi RV-11).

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
- **Decisione:** correggere i casi concreti a basso rischio e chiudere il contratto bulk delete richiesto dall'arbitrato.
- **Correzioni:**
  - limite numerico intero e massimo applicato nella UI e nel comando Rust;
  - errori di picker, appunti e apertura portale mostrati separatamente;
  - `pasteEmpty` non viene più usato per gli errori di encoding;
  - bulk delete usa l'identità delle righe selezionate e restituisce quattro stati per ID;
  - la UI conta i gruppi restituiti, non `richiesti − falliti`.
- **File:** `src/numbers.ts`, `src/numbers.test.ts`, `src/App.tsx`, `src/components/SettingsDialog.tsx`, `src/components/Wizard.tsx`, `src/i18n.ts`, `src-tauri/src/commands.rs`, `src-tauri/src/gokapi.rs`.
- **Test:** `clampUploadLimit`, `bulk_statuses_are_distinct`, `rejects_duplicate_bulk_ids_before_any_request`, test i18n `bulkDeleteSummary`.
- **Aperti:** manca l'età dell'ultimo sync riuscito e una diagnostica più ricca dei quattro esiti.

### RV-16 — Copertura dei flussi principali

- **Esito:** confermata.
- **Decisione:** aggiungere test mirati alle correzioni effettuate e all'arbitrato, usando store simulati e mount React controllati.
- **Correzioni:** nuovi test Rust per redirect, file-too-large, connessione V2, fallback senza consenso, retry obsoleto, preferenze, migrazione ripetuta, riapertura, cache, rotazione stessa URL, upload/sync tardivi e bulk interrotto; nuovi test Vitest per history, numeri, URL, montaggio App, risultati stale e autostart.
- **File:** `src-tauri/src/{gokapi,commands,state,credentials,zip}.rs`, `src/{history,numbers,url,i18n}.test.ts`, `src/App.test.tsx`, `src/{history,numbers,url}.ts`, `.github/workflows/ci.yml`.
- **Test:** 25 test frontend in 8 file; 29 test Rust su Windows (30 su Linux con il test symlink).
- **Aperti:** nessun contratto con un Gokapi locale reale, nessun test nativo multipiattaforma del keyring; le interruzioni sono simulate con closure deterministiche, non con un processo terminato forzatamente.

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
| `npm test` | 8 file, 25 test superati (bootstrap/wizard, sync/delete stale, bulk summary, autostart failure) |
| `npm run build` | TypeScript e Vite superati |
| `npm audit` | 0 vulnerabilità (produzione e sviluppo) |
| `cargo fmt -- --check` | superato |
| `cargo test` | 29 test superati su Windows (30 su Linux con symlink) |
| `cargo clippy --all-targets -- -D warnings` | superato |
| `cargo audit` | 0 vulnerabilità; 6 warning di manutenzione/unsoundness |
| YAML workflow | parsing riuscito |
| Simulazione manifest release | asset completi accettati; asset macOS mancante rifiutato |
| Smoke test browser di produzione | vista principale renderizzata, nessuna eccezione React |
| Smoke test desktop migrazione | preferenze e URL precompilati, wizard di riconferma, nessuna chiave attivata, zero eccezioni |
| `git diff --check` | superato |

## Evoluzioni architetturali non effettuate

1. **Gestore multi-profilo selezionabile** (RV-02/RV-03): V2 garantisce una sola connessione attiva coerente; salvare/riprendere più profili come funzionalità utente resta un'evoluzione futura.
2. **Raccolta incrementale dei log** (RV-11): richiede una cache dei timestamp per connessione, gestione della rotazione e una misurazione del carico; non è stata implementata senza dati.
3. **Sostituzione di dipendenze non mantenute** (RV-25): la sostituzione di `chrono` e dello stack GTK/WebKit è un intervento ampio e potenzialmente incompatibile; resta monitorata.

## Stato finale

L'arbitrato approvato è stato implementato. Il formato attivo è `connection-v2.json` + record credenziale a slot + `history-v2.json`; i file legacy `settings.json`, `history.json`, la chiave globale e il fallback globale non vengono letti come connessione attiva. Le preferenze vengono conservate nella migrazione, la chiave va reinserita una volta e la visibilità dello storico legacy è sospesa fino al primo sync/upload della connessione confermata. Nessun file remoto viene cancellato dalla migrazione. Le correzioni sono nei commit successivi a `ca438cf`; non è stato effettuato push, tag o release.
