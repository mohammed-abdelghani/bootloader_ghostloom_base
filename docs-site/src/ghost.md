# Ghost Layer

`gl-ghost` implements copy-on-write pages over a backing store: checkpoints,
branches (frozen snapshot diffs), page elision (zero pages + content-hash
dedup, docs/05 §13), promote-to-backing, and M0/M1/M2 exposure levels.
