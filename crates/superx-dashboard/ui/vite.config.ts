import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'

// `npm run dev` asks the running program (superx-dashboard start) for /api.
export default defineConfig({
  plugins: [react()],
  server: {
    // The program answers only under its own name: the proxy sends it.
    proxy: { '/api': { target: 'http://127.0.0.1:6001', changeOrigin: true } },
  },
})
