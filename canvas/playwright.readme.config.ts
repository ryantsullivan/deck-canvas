import { defineConfig } from '@playwright/test';
import base from './playwright.config';

// Takes the pictures in the README (`pnpm readme:pictures`). CI runs it too, without keeping them, so
// a change to the page that the script no longer fits is noticed in the pull request that makes it.
export default defineConfig({
  ...base,
  testDir: './readme',
  workers: 2,
  reporter: 'list',
  use: { ...base.use, viewport: { width: 1440, height: 900 }, deviceScaleFactor: 2 },
});
