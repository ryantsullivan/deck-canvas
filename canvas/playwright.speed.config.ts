import { defineConfig } from '@playwright/test';
import base from './playwright.config';

/** The speed targets, one test at a time. */
export default defineConfig({
  ...base,
  testIgnore: [],
  testMatch: 'speed.spec.ts',
  workers: 1,
  // A machine that others share can be held up once.
  retries: 2,
});
