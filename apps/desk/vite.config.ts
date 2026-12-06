import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const dir = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(dir, '../..');

export default defineConfig({
  root: dir,
  base: './',
  plugins: [react()],
  resolve: {
    dedupe: ['react', 'react-dom'],
  },
  server: {
    port: 1421,
    strictPort: true,
    host: '127.0.0.1',
    fs: {
      allow: [root],
    },
  },
  build: {
    outDir: path.resolve(root, 'dist-desk'),
    emptyOutDir: true,
    target: 'es2022',
    sourcemap: false,
  },
});
