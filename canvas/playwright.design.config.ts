import { defineConfig, type PlaywrightTestConfig } from '@playwright/test';
import { fileURLToPath } from 'node:url';
import { galleryConfig } from '@canvas/design/testing';

// The shared design system's gallery with this canvas's styles on top, against the design system's own
// screenshots: a rule here that changes a shared component fails.
const design = fileURLToPath(new URL('../vendor/canvas-design', import.meta.url));
const place = process.env.CI ? 'ci' : 'local';
const config = galleryConfig({
  port: Number(process.env.GALLERY_PORT ?? 4761),
  command: 'node node_modules/vite/bin/vite.js',
  testDir: './design',
});
export default defineConfig({
  ...config,
  snapshotPathTemplate: `${design}/e2e/__screenshots__/{platform}-${place}/{arg}{ext}`,
  // The shared pictures change only in the design system.
  updateSnapshots: 'none',
  webServer: { ...(config.webServer as { command: string }), cwd: design },
} satisfies PlaywrightTestConfig);
