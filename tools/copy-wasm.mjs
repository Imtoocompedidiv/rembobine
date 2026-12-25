import { copyFileSync } from 'node:fs';

const built = '../target/wasm32-unknown-unknown/release/rembobine_wasm.wasm';
copyFileSync(new URL(built, import.meta.url), new URL('../web/rembobine.wasm', import.meta.url));
