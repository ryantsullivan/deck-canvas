import { defineConfig } from '@playwright/test';

export default defineConfig({
  testDir: 'e2e',
  // Times are only worth something with nothing else running (playwright.speed.config.ts).
  testIgnore: 'speed.spec.ts',
  timeout: 30_000,
  // Each file runs its own engine on its own copy of a deck, so files can run side by side.
  workers: 3,
  reporter: process.env.CI ? [['list'], ['html', { open: 'never' }]] : 'list',
  use: {
    browserName: 'chromium',
    launchOptions: process.env.PW_CHROMIUM_PATH
      ? { executablePath: process.env.PW_CHROMIUM_PATH }
      : {},
    trace: 'off',
  },
});
