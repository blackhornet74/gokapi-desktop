# Risoluzione dei rilievi dell’arbitrato — Gokapi Desktop

**Stato corrente:** le regressioni A4 e A5 indicate in `REVIEW_CLOSURE.md` sono state riprodotte e corrette. Le verifiche locali sono passate; A9 è stato verificato anche su macOS nativo Apple Silicon il 29 novembre 2026 (evidenze nella sezione [Verifica A9](#verifica-a9--macos-nativo)). I risultati iniziali in questa pagina sono storici; le nuove evidenze e la procedura macOS sono nella sezione [Intervento dopo la chiusura indipendente](#intervento-dopo-la-chiusura-indipendente).

## Consegna iniziale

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

Riferimento: prove vincolanti dell’arbitrato (`REVIEW_ARBITRATION.md`, non incluso in questo repository). A9 indica la verifica di piattaforma richiesta in aggiunta agli otto casi funzionali.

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
| **A9** | **Verificato** | Sostituzione/riapertura su Windows x64, Linux x64 (Ubuntu 26.04 su WSL, dati sul filesystem Linux) e macOS 26.6.2 arm64 su APFS con toolchain native. La procedura macOS ha eseguito i 5 test previsti; la suite Rust completa conta 35 test passati. Nessun accesso al Portachiavi personale né a Gokapi. |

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

## Intervento dopo la chiusura indipendente

**29 novembre 2026.** Base: `578dd439ad34a13093e639ede27acaec5a9fba70`, branch `main` pulito per i file tracciati. Letto integralmente `REVIEW_CLOSURE.md` (non incluso in questo repository); rieseguiti gli harness del validatore con dati sintetici. Le correzioni riguardano solo A4 e A5. I rapporti precedenti sono intatti e i commit restano locali.

### A4 — Una cache obsoleta non può riacquistare autorità al riavvio

- **Riproduzione e causa.** Su NTFS, un handle con sola condivisione di lettura lasciava il vecchio `history-v2.json` leggibile ma ne impediva sostituzione e rimozione. Dopo una cancellazione confermata, la cache era invalidata in RAM; riaprendo `AppState`, il vecchio file dello stesso account tornava a mostrare la riga e ad ammetterne l’ID (`stale_row_visible=true`, `delete_admitted=true`). Il nuovo test di regressione ha fallito nello stesso punto su `578dd43`.
- **Correzione.** `history-v2.checkpoint.json` prova quale snapshot di cache è stato scritto e verificato. Prima di ammettere refresh, upload o delete si revoca la prova su disco, sotto la stessa esclusione di identità e appartenenza degli ID. Se la revoca fallisce, il comando si ferma prima dell’HTTP. Con richieste concorrenti non si ripubblica la prova finché ne resta una pendente. Un errore di cache non annulla il successo remoto; un esito di mutazione incerto richiede un refresh. All’avvio uno snapshot con un ID di checkpoint viene ignorato se manca la prova corrispondente; una cache V2 di build precedenti, priva di ID, resta visibile in sola lettura fino a un refresh riuscito. Manifesto, slot delle credenziali e file legacy mantengono i loro ruoli e formati.
- **Verifica.** Il test Windows mantiene intatti i byte obsoleti, constata che la riga non ricompare e l’ID non viene ammesso, poi conferma la ripresa dopo il refresh. Le prove aggiuntive verificano zero invii quando non si può revocare un checkpoint valido, nessuna riabilitazione dopo un sync mentre un delete è pendente, permanenza offline di una cache già verificata quando `View` è negato e nessuna promozione della vecchia cache tramite un solo upload. Riferimenti: [`state.rs`](src-tauri/src/state.rs#L640), [`state_tests.rs`](src-tauri/src/state_tests.rs#L524), [`commands.rs`](src-tauri/src/commands.rs#L768).

### A5 — La copia di fallback deve riottenere l’ammissione

- **Riproduzione e causa.** La copia automatica di A avviava il plugin. Dopo il commit di B e la comparsa del suo storico, il rifiuto del plugin causava una seconda scrittura, via `navigator.clipboard`, con il link di A (`fallback=1`, origine A, attiva B). I controlli del chiamante sopprimevano toast e notifiche, ma non coprivano il nuovo tentativo dentro `copyText`.
- **Correzione.** [`copyText`](src/api.ts#L72) verifica lo stesso intento subito prima di ogni scrittura. [`App.tsx`](src/App.tsx#L341) passa il controllo sull’identità completa e sulla sequenza dell’azione, sia per la copia automatica sia per quella manuale. Se l’intento è scaduto il fallback non parte; se A è ancora attiva il fallback resta disponibile.
- **Verifica.** I test React eseguono il vero `copyText`, simulando solo IPC e le due destinazioni degli appunti. Su `578dd43` fallivano entrambi i casi con rotazione (manuale e automatico); senza rotazione il controllo passava. Ora passano tutti e tre. L’harness browser sulla build di produzione osserva **zero** scritture di fallback dopo l’attivazione di B, nessun toast e nessuna notifica; il controllo con A attiva osserva una scrittura. Riferimento: [`App.test.tsx`](src/App.test.tsx#L358).

### Evidenze prima e dopo

| Prova | `578dd43` | Candidato `0b0a429` |
| --- | --- | --- |
| Rust Windows, regressione `a_locked_stale_history_file_cannot_authorize_delete_after_reopening` | Fallisce all’ammissione dopo riavvio. | Passa. Harness indipendente: **17 passati**, `stale_row_visible=false`, `delete_admitted=false`. Nessun HTTP. |
| React, `npm test -- src/App.test.tsx -t 'checks the connection at'` | **2 falliti, 1 passato**. | **3 passati**, inclusi nella suite completa. |
| Harness browser del validatore, Chrome headless su loopback con IPC simulato | **6 passati, 1 fallito** (fallback dopo il cambio). | **7 passati**: fallback bloccato sotto B e ancora disponibile sotto A, bootstrap e wizard, bulk IT/EN, commit rifiutato senza autostart. |
| Suite di progetto, Windows 11 x64 | 30 Rust e 43 frontend nella chiusura. | **35 Rust** con `cargo test --locked --manifest-path src-tauri/Cargo.toml --offline`; **46 frontend** in 8 file con `npm test`. `cargo fmt -- --check`, `npm run build` e build Tauri debug Windows senza bundle riusciti. |
| Primitive e fallback su Linux (Ubuntu 26.04/WSL2, ext4) | 16 test nella chiusura. | **17 passati** nell’harness con i moduli Rust del candidato. Secret Service assente e non attivabile sul bus D-Bus privato; nessun uso del keyring personale. |

**Stato per criterio:** A4 e A5 verificati nelle prove appena descritte. Le suite complete e gli smoke di regressione confermano i percorsi già superati di A1, A2, A3, A6, A7 e A8. A9 è **verificato**: Windows e Linux erano già confermati, macOS è stato verificato il 29 novembre 2026 su Apple Silicon. Questi sono gli esiti dell’intervento, da sottoporre a verifica indipendente.

**Commit delle correzioni:**

- `72c7d09171c2b847990d803065b427897db66a8a` — A4: `src-tauri/src/{state,state_tests,commands}.rs`, `README.md`, `docs/ARCHITECTURE.md`.
- `0b0a429c5912c2183500642e69fb902660ccb4f8` — A5: `src/{api.ts,App.tsx,App.test.tsx}`; candidato contenente entrambe le correzioni.

### Verifica A9 — macOS nativo

**Eseguita il 29 novembre 2026.** Ambiente: macOS 26.6.2 (build 25G83) su **Apple Silicon** (arm64), volume locale **APFS**, Xcode Command Line Tools, Node.js 24.21.0, rustc 1.100.1 (`aarch64-apple-darwin`). Il candidato `0b0a429c5912c2183500642e69fb902660ccb4f8` è stato estratto con `git archive` in una directory temporanea con `TMPDIR` dedicato. I test usano directory temporanee, fixture sintetiche e uno store simulato; non avviano l’app, non accedono al Portachiavi personale e non chiamano Gokapi.

**Esito:** 5 test eseguiti, 5 passati, 0 falliti; `npm run build` riuscito. La suite Rust completa sull’HEAD `7e195fe` (`cargo test --locked --manifest-path src-tauri/Cargo.toml --lib`) riporta **35 passati, 0 falliti**; la suite frontend (`npm test`) riporta **46 passati** in 8 file.

| Test eseguito | Esito |
| --- | --- |
| `atomic_file::tests::temporary_file_is_private_before_the_first_write` | ok (permessi `0600` prima della prima scrittura) |
| `atomic_file::tests::replaces_existing_file_and_discards_an_uncommitted_candidate` | ok (sostituzione di una destinazione esistente) |
| `credentials::tests::writes_and_rereads_a_file_record_exactly` | ok (rilettura del record da file) |
| `state::tests::after_replacement_reopen_reads_new_pair_and_bootstrap_resolves_uncertainty` | ok (rilettura dello stato ai confini della sostituzione del manifesto) |
| `commands::tests::refresh_cannot_restore_restart_trust_while_a_delete_is_pending` | ok (rilettura della cache nei passaggi del checkpoint) |

Procedure riproducibile usata (script originale della consegna):

```bash
set -euo pipefail
test "$(uname -s)" = Darwin
test "$(uname -m)" = arm64
xcrun --find clang
repo="$(git rev-parse --show-toplevel)"
candidate=0b0a429c5912c2183500642e69fb902660ccb4f8
umask 077
scratch="$(mktemp -d "${TMPDIR:-/tmp}/gokapi-a9.XXXXXX")"
mkdir "$scratch/source" "$scratch/test-data"
git -C "$repo" archive --format=tar "$candidate" | tar -xf - -C "$scratch/source"
cd "$scratch/source"
export TMPDIR="$scratch/test-data"
printf 'Log: %s\n' "$scratch/a9.log"

{
  printf 'Commit: %s\n' "$candidate"
  sw_vers
  uname -m
  rustc -vV
  node --version
  diskutil info "$(df -P "$scratch" | awk 'NR == 2 { print $1 }')" |
    grep 'File System Personality'
  npm ci --no-audit --no-fund
  npm run build

  for selector in \
    atomic_file::tests \
    credentials::tests::writes_and_rereads_a_file_record_exactly \
    state::tests::after_replacement_reopen_reads_new_pair_and_bootstrap_resolves_uncertainty \
    commands::tests::refresh_cannot_restore_restart_trust_while_a_delete_is_pending
  do
    cargo test --locked --manifest-path src-tauri/Cargo.toml --lib \
      "$selector" -- --test-threads=1
  done
} >"$scratch/a9.log" 2>&1
cat "$scratch/a9.log"
```

**Esito osservato:** 2 test passati per `atomic_file::tests` (incluso `0600` alla creazione e sostituzione di una destinazione esistente), 1 per la rilettura del record da file, 1 che riapre lo stato ai confini della sostituzione del manifesto nei due store simulati e 1 che riapre la cache nei passaggi del checkpoint. Dati registrati: commit `0b0a429c5912c2183500642e69fb902660ccb4f8`, macOS 26.6.2 build 25G83, arm64, APFS, rustc 1.100.1. Un filtro che esegue zero test non vale come prova.
