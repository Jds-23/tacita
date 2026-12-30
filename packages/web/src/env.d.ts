/// <reference types="vite/client" />

declare const __FIXTURE__: boolean;
declare const __FIXTURE_URL__: string;
declare const __RELAYER_URL__: string;
declare const __TEST_RUN__: { readonly swap: string; readonly tampered: string };
declare const __INDEXER_URL__: string;
declare const __FAUCET_URL__: string;
declare const __WALLETCONNECT_ID__: string;
declare const __WALLETCONNECT_RELAY__: string;

interface Window {
  freighter?: boolean;
}
