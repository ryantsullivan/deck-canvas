import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';

export default defineConfig({
  plugins: [react()],
  // The page is at /k/deck/, on a port that another canvas's engine may have.
  base: './',
  build: {
    outDir: 'dist',
    // Everything the page needs ships with the plugin: fonts, icons and the deck model.
    assetsInlineLimit: 0,
    sourcemap: true,
  },
  server: { host: '127.0.0.1' },
});
