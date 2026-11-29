# Risoluzione dei rilievi dell’arbitrato — Gokapi Desktop

**29 novembre 2026.** Correzioni implementate in `b4ad43a5de33247e87e6a43c96fef3385b32da0e` (`fix: make V2 connection recovery and history transitions coherent`). Le prove obbligatorie funzionali passano negli ambienti disponibili. Manca la verifica nativa delle primitive di persistenza su macOS, richiesta dall’arbitrato. Il lavoro è consegnato per la verifica indipendente.

**Base Git:** `183315935d8ebdba9d9b43d52b7ab17da2343bf0`, branch `main`, sette commit avanti rispetto al riferimento locale `origin/main`. All’avvio non c’erano modifiche tracciate; `REVIEW.md`, `REVIEW_VALIDATION.md`, `REVIEW_ARBITRATION.md` e `REVIEW_FINAL_VALIDATION.md` erano già non tracciati. Tutti i rapporti precedenti, incluso `REVIEW_RESPONSE.md`, sono rimasti intatti. Questo rapporto è in un commit separato. Nessun push.

## Cause e correzioni

| Rilievo | Causa e correzione |
| --- | --- |
| **F1 — Pubblicazione e letture incoerenti** | Connessione, cache e verifica degli ID erano protette separatamente. `AppState` usa ora una sola esclusione per pubblicare manifesto e vista, ammettere lo snapshot con URL e chiave, verificare gli ID per delete e aggiornare la cache. Preparazione e HTTP restano fuori dal lock dei lettori. La risposta contiene lo storico ottenuto dalla stessa mutazione, non quello riletto in un secondo momento. |
| **F2 — Commit incerto, slot attivo e formato futuro** | Il salvataggio non distingueva un manifesto irriconoscibile da una nuova installazione; con stato sospeso ricavava lo slot da una connessione RAM mancante. Ora il manifesto riconosciuto riserva lo slot anche quando il suo record non è leggibile; un formato ignoto resta intatto. Dopo un esito incerto i comandi autenticati si fermano e bootstrap riparte soltanto se può verificare manifesto e record referenziato. La pulizia degli slot V2 inattivi gira separatamente, dopo commit o recupero certo; se fallisce viene registrata e ritentata al successivo avvio, salvataggio o recupero. |
| **F3 — Permessi e sostituzione** | Il fallback restringeva i permessi dopo avere scritto il record. La primitiva comune apre un temporaneo esclusivo nella stessa directory, con `0600` fin dalla creazione su Unix e i permessi ereditati dalla directory utente su Windows. Sincronizza il file e, su Unix, la directory; sostituisce la destinazione esistente senza cancellarla prima. L’abbandono o un errore di scrittura/sostituzione rimuovono il temporaneo del tentativo. |
| **F4 — Cache non persistita e primo sync offline** | Una riga presente solo in RAM superava il controllo di delete, e il frontend segnalava solo i problemi di autorizzazione. La cache non durabile non abilita più delete; il risultato di un’operazione remota riuscita resta separato. Un refresh valido ripristina l’abilitazione dopo la persistenza. File legacy, cache corrotte e cache miste non sono usati come autorità. La UI mostra un avviso anche offline. |
| **F5 — Intenti ed effetti tardivi** | Il frontend invalidava le operazioni dopo il salvataggio; risultati e conferme si basavano in alcuni casi sulla sola revisione. L’IPC ora trasporta l’identità completa. React sospende azioni e applicazione dei risultati durante il cambio, aspetta bootstrap in caso di risposta persa, invalida selezioni e intenti della generazione precedente e rilascia i temporanei. Controlla origine e vista prima di applicare snapshot, errori, progressi, copia e notifiche. Un upload già ammesso può terminare sulla connessione d’origine senza modificare quella nuova. |
| **F6 — Convergenza dopo mutazioni** | Il contatore frontend faceva saltare il refresh proprio in presenza di una mutazione concorrente. La revisione di mutazione Rust ora accompagna ogni snapshot di storico; la UI scarta consegne fuori ordine e riaccoda un sync quando il conflitto riguarda la stessa connessione. Un cambio di sole preferenze mantiene lo slot, l’identità, lo storico e la coda. |
| **R1 — Autostart in migrazione** | Il wizard usava `false` come nuova scelta anche se l’utente si limitava a riconfermare la connessione. Ora legge il valore esistente e, durante la migrazione, invoca il plugin solo se l’utente cambia la scelta. Sia il wizard sia Impostazioni applicano la vista confermata prima di tentare il plugin. |

Il formato V2 e i suoi nomi su disco restano compatibili; non sono introdotte nuove scritture nei file legacy. Non sono stati usati dati, credenziali o servizi Gokapi reali.

## Accettazione

Riferimento: [prove vincolanti dell’arbitrato](REVIEW_ARBITRATION.md#L67-L82). A9 indica la verifica di piattaforma richiesta in aggiunta agli otto casi funzionali.

| ID | Esito delle verifiche | Evidenza |
| --- | --- | --- |
| **A1** | **Verificato** | Prova deterministica con barriere/gate: preparazione parallela a vista, sync, upload e delete; URL diverso e rotazione sullo stesso URL. A rimane coerente durante la preparazione, l’HTTP sospeso non blocca il commit di B, un retry di A è respinto. [`commands.rs`](src-tauri/src/commands.rs#L537) |
| **A2** | **Verificato** | Guasti nei due store prima/dopo scrittura e in verifica; interruzione prima/dopo la sostituzione, al primo salvataggio e alla rotazione. Nuovo `AppState` con fixture persistenti separate; manifesto futuro o illeggibile, slot assente/discordante, recupero da bootstrap e pulizia esclusa mentre la scelta è incerta. [`state_tests.rs`](src-tauri/src/state_tests.rs#L251) |
| **A3** | **Verificato** | Rifiuto senza consenso, fallback anche quando il keyring non può cancellare, riapertura da file, ritorno del keyring senza cambio di fonte, passaggio esplicito file → keyring e retry della pulizia. Prova Unix dei permessi prima della prima scrittura e smoke Linux senza Secret Service. [`state_tests.rs`](src-tauri/src/state_tests.rs#L385), [`atomic_file.rs`](src-tauri/src/atomic_file.rs#L82) |
| **A4** | **Verificato** | Due avvii per schema legacy assente, `0` e `1`; URL/ID riutilizzati, nessun polling prima della riconferma, file legacy intatti, cache V2 riaperta e autorizzazione al delete negata se non persistita. React verifica conservazione di preferenze e autostart, avviso offline/`View` negato e recupero al primo refresh riuscito. [`state_tests.rs`](src-tauri/src/state_tests.rs#L168), [`App.test.tsx`](src/App.test.tsx#L150) |
| **A5** | **Verificato** | Richieste simulate: vecchio upload, risposta sync vuota, errore sync/delete, conferma ancora aperta, selezione con ID riutilizzato, ZIP e immagine temporanei e copia completata dopo il cambio. Il backend rifiuta prima dell’HTTP URL errato, ID ignoti e duplicati; la cache di B rimane intatta anche alla riapertura. B può avviare un upload mentre il precedente termina. [`commands.rs`](src-tauri/src/commands.rs#L537), [`App.test.tsx`](src/App.test.tsx#L188) |
| **A6** | **Verificato** | Un sync antecedente a upload o delete non sovrascrive la mutazione; il refresh accodato converge. Salvare solo preferenze preserva snapshot/cache e mantiene i job correnti. [`commands.rs`](src-tauri/src/commands.rs#L713), [`App.test.tsx`](src/App.test.tsx#L257) |
| **A7** | **Verificato** | Quattro esiti disgiunti su esattamente tre invii simulati, con nomi uguali; zero invii per selezione già obsoleta e nessuna rimozione dalla cache di B. Mantiene il conteggio IT/EN e la distinzione tra eliminazione e file già assente. [`commands.rs`](src-tauri/src/commands.rs#L661), [`i18n.test.ts`](src/i18n.test.ts) |
| **A8** | **Verificato** | `enable` e `disable` falliscono separatamente nei due flussi con un solo commit e vista funzionante; nessuna chiamata al plugin quando il commit non è confermato; «Controlla aggiornamenti» non salva. Le transizioni bootstrap → principale e wizard → principale passano anche con la build browser di produzione. [`App.test.tsx`](src/App.test.tsx#L350) |
| **A9** | **Parziale — verifica macOS mancante** | Sostituzione/riapertura su Windows x64 e Linux x64 (Ubuntu 26.04 su WSL, dati sul filesystem Linux). Smoke Linux con D-Bus isolato, senza Secret Service disponibile. Nessun ambiente macOS disponibile. |

## Test prima e dopo

| Verifica | Baseline `1833159` | Correzione `b4ad43a` |
| --- | --- | --- |
| `npm test` | 25 test passati. Le prove indipendenti avevano riprodotto quattro errori: avviso offline, autostart migrato, refresh durante il commit e mancato refresh di riconciliazione. | **43 passati** in 8 file, inclusi i casi corrispondenti e la consegna tardiva di successi/errori. |
| `cargo test --locked --manifest-path src-tauri/Cargo.toml --offline` (Windows) | 29 test passati. Le prove indipendenti avevano dimostrato che si poteva preparare un sostituto di un manifesto futuro e che una cache non salvata poteva autorizzare delete. | **30 passati**. I vecchi scenari del protocollo sono coperti dai nuovi test con più combinazioni, riaperture da disco e trasporti simulati. Formattazione Rust verificata. |
| `npm run build`; `npm run tauri -- build --debug --no-bundle -- --offline --locked` | Build TypeScript/Vite passata; binario Tauri non provato nella validazione precedente. | Entrambe passate su Windows. Eseguiti anche i due smoke funzionali della build web con Chrome headless su loopback, incluso il completamento del wizard; nessun React `#310`. |
| Primitive e fallback Linux | Non eseguiti. | **16 test passati** in un harness isolato con i moduli di persistenza reali (compreso `SystemCredentialStore`) e la normalizzazione URL del progetto. Bus di sessione privato e directory XDG isolate; nessuna modifica allo store personale. |

I test di interruzione riaprono i file ai confini del commit o iniettano errori; non simulano la perdita di alimentazione o un guasto fisico. Il test Linux prova la persistenza e il fallback nativo, non l’intera UI Tauri/WebKit: le dipendenze native della UI non sono installate in WSL. La build Windows è un binario debug senza installer.

## File modificati

- **Persistenza e backend:** `src-tauri/src/atomic_file.rs`, `commands.rs`, `credentials.rs`, `gokapi.rs`, `lib.rs`, `state.rs`.
- **IPC e interfaccia:** `src/App.tsx`, `api.ts`, `history.ts`, `i18n.ts`, `types.ts`, `components/HistoryList.tsx`, `components/UploadQueue.tsx`, `components/Wizard.tsx`.
- **Test:** `src-tauri/src/state_tests.rs`, test in `src-tauri/src/{atomic_file,commands,credentials}.rs`, `src/App.test.tsx`, `src/history.test.ts`.
- **Documentazione:** `README.md`, `docs/ARCHITECTURE.md`, `REVIEW_RESOLUTION.md`.

## Residui e limiti

- **Bloccante per completare l’accettazione dell’arbitro:** eseguire sostituzione e riapertura delle primitive su macOS. I test Unix sono presenti, ma un esito Linux non costituisce una verifica macOS.
- **Non bloccanti:** nessun altro difetto funzionale osservato nelle prove eseguite. La verifica indipendente e l’eventuale distribuzione restano distinte da questo intervento.
