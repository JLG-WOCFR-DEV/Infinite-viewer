# Corpus R7: similarity bench

Photos for `apps/similarity-lab` (roadmap v2, jalon S). They are **not in the repository**; `manifest.tsv` names each
one with its public URL, its licence and its SHA-256.

```sh
python3 scripts/similarity-corpus.py fetch --root /path/to/corpus/R7
python3 scripts/similarity-corpus.py verify --root /path/to/corpus/R7
python3 scripts/similarity-lab.py --root /path/to/corpus/R7
```

| Source                           | Licence                                            | Role in the bench                           |
| -------------------------------- | -------------------------------------------------- | ------------------------------------------- |
| HDR+ (Google), merged results    | CC BY-SA 4.0                                       | series, isolated photos, generated variants |
| MIT Multi-Illumination, test set | CC BY 4.0                                          | one scene under 5 lights                    |
| HPatches, its own `v_` sequences | MIT for the repository, which does not name photos | one scene from 6 angles                     |

## Groups

`hdrplus-groups.tsv` holds the groups of the HDR+ photos, annotated by eye on contact sheets
(`similarity-lab sheets`) before any score was computed. Two photos are in one group when they show the **same main
subject in the same place, in the same burst of shooting**: a person sorting them would keep the best one or two. A
change of framing, zoom or angle keeps the group; a new subject starts another, even seconds later. A photo that is not
listed is alone in its group.

The annotation is a first pass by Claude, one annotator only. Correct a line and rerun the bench if you disagree.
