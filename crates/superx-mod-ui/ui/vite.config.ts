import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'

// Dev: `npm run dev` proxies /api to the running OS (superx ui url).
export default defineConfig({
  plugins: [react()],
  server: {
    proxy: {
      // The server answers only under its own name: the proxy sends it.
      '/api': { target: 'http://127.0.0.1:5150', changeOrigin: true },
    },
  },
})
