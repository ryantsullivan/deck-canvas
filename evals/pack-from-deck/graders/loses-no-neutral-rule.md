---
type: regex
target: { source: file, path: packs/larkspur/rules.json }
pattern: '"finishes"\s*:(?![^\]]*glow)'
match: not_contains
---
