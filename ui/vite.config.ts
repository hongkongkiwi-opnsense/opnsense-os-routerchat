import { sveltekit } from '@sveltejs/kit/vite';
import { defineConfig } from 'vite';

export default defineConfig({
  plugins: [sveltekit()],
  server: {
    port: 5173,
    proxy: {
      '/routerchat-api': {
        target: 'http://127.0.0.1:8610',
        changeOrigin: false
      }
    }
  }
});
