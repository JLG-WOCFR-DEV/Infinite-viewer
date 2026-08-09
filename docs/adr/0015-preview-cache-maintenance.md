# ADR-0015 — Budget disque et réconciliation du cache de previews

- **Statut :** accepté
- **Date :** 2026-08-07

## Contexte

Le cache de previews est content-addressed sur disque, tandis que SQLite conserve des références par asset, LOD et révision géométrique. Trois états divergents sont possibles après un crash, une mise à jour ou une interruption pendant la publication :

1. un enregistrement SQLite pointe vers un fichier absent ;
2. un fichier n'est plus référencé par aucun enregistrement ;
3. les blobs valides dépassent durablement le budget disque.

Un même blob peut être référencé par plusieurs assets ou plusieurs entrées de catalogue. Une éviction fondée uniquement sur les lignes SQLite compterait alors plusieurs fois les mêmes octets et pourrait supprimer un fichier encore utilisé.

## Décision

1. Le cache de previews dispose d'un budget initial de **2 Gio**, configurable ultérieurement.
2. Une maintenance est lancée en tâche bloquante au démarrage, sans retarder la création de la fenêtre.
3. Les enregistrements sont lus dans l'ordre LRU persistant : `last_accessed_at`, puis `created_at`, puis `cache_key`.
4. La maintenance ne traite que la représentation `preview`. Les futurs caches vidéo, waveform ou HDR auront leur propre racine et leur propre politique.
5. Les entrées pointant vers un fichier absent, un chemin dangereux ou une taille incohérente sont supprimées du catalogue.
6. Les lignes partageant le même `relative_path` sont regroupées en un seul blob physique. Sa récence est le maximum des accès de toutes ses références.
7. L'éviction supprime un blob entier et toutes ses références seulement lorsque le total des **blobs uniques** dépasse le budget.
8. Un fichier non référencé n'est supprimé qu'après une période de grâce d'une heure. Cette fenêtre protège un blob publié sur disque mais pas encore enregistré dans SQLite.
9. Les liens symboliques sont ignorés pendant l'inventaire. Les lectures et suppressions continuent à vérifier que le chemin canonique reste sous la racine du cache.
10. Les répertoires vides sont nettoyés après la réconciliation.

## Conséquences

- Le cache ne croît plus sans limite entre les sessions.
- Deux assets partageant un blob ne doublent pas son coût disque et ne peuvent pas se l'évincer mutuellement par erreur.
- Un crash entre publication du fichier et transaction SQLite ne provoque pas une suppression immédiate au redémarrage.
- La maintenance actuelle s'exécute au démarrage seulement. Une commande manuelle, un réglage de budget et une maintenance incrémentale en pression disque pourront être ajoutés après les tests sur catalogue réel.
- La validation définitive nécessite encore Cargo, des tests de concurrence et des essais avec un cache de plusieurs gigaoctets sur macOS et Windows.
