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
