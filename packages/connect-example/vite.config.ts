import { fileURLToPath } from "node:url";
import { defineConfig } from "vite";

const connectSource = (file: string) => fileURLToPath(new URL(`../connect/src/${file}`, import.meta.url));

export default defineConfig({
  resolve: {
    alias: [
      { find: /^@tacita\/connect$/, replacement: connectSource("index.ts") },
      { find: /^@tacita\/connect\/wallets-kit$/, replacement: connectSource("wallets-kit.ts") },
    ],
    dedupe: ["@creit-tech/stellar-wallets-kit", "@stellar/stellar-sdk"],
  },
  server: {
    host: "127.0.0.1",
    port: 5190,
    strictPort: true,
    fs: { allow: [fileURLToPath(new URL("..", import.meta.url))] },
  },
  build: { target: "es2022", chunkSizeWarningLimit: 4000 },
});
