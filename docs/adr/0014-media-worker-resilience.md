# ADR-0014 — Supervision générationnelle du worker média

- **Statut :** accepté
- **Date :** 2026-08-07

## Contexte

Le worker média exécute les décodeurs et manipule des fichiers potentiellement malformés. Son isolement hors-processus n'apporte de valeur que si Atlas sait distinguer une panne temporaire d'un état durable, reprendre les previews demandées et nettoyer les buffers laissés par un crash.

Le système précédent proposait un redémarrage manuel, mais ne détectait ni un handshake bloqué, ni un heartbeat figé. Les fichiers de leases étaient également placés dans un répertoire commun, ce qui rendait leur nettoyage après crash ambigu lorsque plusieurs instances existaient.

## Décision

1. Chaque lancement du worker reçoit une **génération monotone**.
2. Les événements Tauri transportent cette génération. React ignore toute enveloppe qui ne correspond plus au worker courant.
3. La séquence d'événements reste monotone entre générations. Un trou indique une saturation de la file ; l'ordonnanceur frontend abandonne alors ses jobs locaux et les reconstruit depuis l'état désiré du viewport.
4. Le superviseur considère le worker dégradé après trois secondes sans heartbeat et le remplace après huit secondes.
5. Un worker qui n'achève pas son handshake en cinq secondes est remplacé.
6. Les redémarrages automatiques suivent un backoff de 250 ms à 4 s, limité à six tentatives consécutives. Une session redevenue prête réinitialise le compteur d'échecs.
7. Chaque génération utilise un répertoire de leases distinct, protégé par un verrou de fichier détenu par le processus Atlas.
8. Au démarrage, Atlas ne supprime que les sessions dont il peut acquérir le verrou exclusif. Une autre instance active conserve donc ses buffers.
9. Les anciens fichiers plats issus du protocole précédent ne sont supprimés qu'après 24 heures.
10. Les jobs ne sont pas rejoués par le superviseur. Le scheduler React, fondé sur la visibilité et Focus, les soumet à nouveau lorsque la nouvelle génération devient prête.

## Conséquences

- Un crash de codec ne doit plus obliger l'utilisateur à relancer Atlas.
- Les résultats d'une ancienne génération ne peuvent pas alimenter l'atlas GPU du nouveau worker.
- Les leases abandonnés sont récupérés sans supprimer ceux d'une autre instance active.
- La reprise dépend encore du polling de statut effectué par l'application toutes les 350 ms. Une boucle de supervision entièrement autonome pourra remplacer ce déclencheur si les tests runtime le justifient.
- La validation définitive nécessite toujours un exécutable compilé et des scénarios réels de kill, freeze et reprise sur macOS et Windows.

## Amendment L2, 23 October 2026

Protocol 7 negotiates the bounded preview transport before availability. Binary ingress and stdout are independent; generation-bound host grants, rather than worker-advertised lengths, authorize allocation. The same host memory budget survives worker replacement. An accepted native buffer owns its credits until its own lifetime ends, so releasing a capability or reaping its old worker cannot invalidate that consumer.

A broken or truncated binary stream closes the generation. Unconsumed and partial reservations remain charged until kill/wait proves the child no longer owns buffers; only then does the host reclaim them. Complete capabilities expire after 30 seconds. An incomplete issued reservation reaching that deadline invalidates the generation, with a separate five-second no-progress deadline during a started transfer. Idle connections do not trigger that I/O deadline. Diagnostic queue eviction releases an unconsumed complete buffer. Unknown/repeated releases are idempotent, and old-generation releases are never sent to a replacement worker.

Cancellation before a frame starts drops worker ownership before acknowledgement. Once a frame starts, the writer finishes it or fails the whole channel; the host drains a completed cancelled frame even if cancellation metadata arrives first. Stdin EOF closes the publisher, signals decode cancellation and ends the worker without waiting indefinitely for a codec. Two instances have independent rendezvous, secrets, session locks and credit registries. File orphan cleanup and durable cache validation retain their existing responsibilities.

The File fallback uses the same bounded-preview credit registry and maintenance as binary transport. A complete File capability expires before consumption; an active native read keeps both its reservation and its original locked session. Release, expiry, queue eviction and generation invalidation cannot delete that reader's file or refund its live pixels. Worker File publications and deletions run outside the control loop. Cancellation during File I/O is cooperative between system calls; an operation stuck in a system call requires process termination and confirmed reaping before credits can be reclaimed. After rename, File cancellation cleans the backing file before its terminal acknowledgement. Legacy full images and animations also publish asynchronously, without adopting preview quotas. A failed wait retains the process, session and reservations and prevents replacement; fatal termination never waits on a Shutdown write to stdin. During supervisor destruction a retained process is handed to a reaper that keeps ownership until wait succeeds. Session cleanup is deferred to the final reader; a cleanup failure can still be recovered by the locked-session orphan sweep.
