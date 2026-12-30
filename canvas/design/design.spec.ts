import { test } from '@playwright/test';
import { definePatternScreenshots } from '@canvas/design/testing';
import { fileURLToPath } from 'node:url';
import { PATTERNS } from '../../vendor/canvas-design/gallery/patterns';

const styles = fileURLToPath(new URL('../src/canvas.css', import.meta.url));

// The gallery waits for its patterns, so the styles are there before a picture is taken.
test.beforeEach(async ({ page }) => {
  page.on('domcontentloaded', () => void page.addStyleTag({ path: styles }));
});

definePatternScreenshots(test, { patterns: PATTERNS });
