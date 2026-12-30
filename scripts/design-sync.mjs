#!/usr/bin/env node
// Vendors the shared design system and engine (canvas-design) into vendor/canvas-design:
//
//   node scripts/design-sync.mjs <tag or full commit>
//
// Never edit the copy by hand: change canvas-design and sync again.
import { sync } from '../vendor/canvas-design/plugin/design-sync.mjs';

sync(new URL('..', import.meta.url));
