import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';

// Relative base: the build works at any path (a GitHub Pages project URL or a custom domain).
export default defineConfig({
  base: './',
  plugins: [react()],
  build: { target: 'es2022' }
});
