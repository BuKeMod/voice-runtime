import { readFile, writeFile } from 'node:fs/promises';

const [text, output] = process.argv.slice(2);
if (!text || !output || !/^[\p{Script=Thai}\d\s]+$/u.test(text) || !/\p{Script=Thai}/u.test(text)) {
  console.error('Usage: node scripts/thai-g2p.mjs "Thai text" OUTPUT.i64');
  process.exit(1);
}
const capy = new URL('../.phase0/capy/docs/', import.meta.url);
const g2p = new URL('vendor/makham-g2p/', capy);
const { G2P } = await import(new URL('g2p.js', g2p));
const dict = JSON.parse(await readFile(new URL('dict.json', g2p), 'utf8'));
const vocab = JSON.parse(await readFile(new URL('model/vocab.json', capy), 'utf8'));
const phonemes = new G2P(dict).convert(text);
const ids = [0];
for (const symbol of phonemes) {
  if (!Object.hasOwn(vocab, symbol)) {
    throw new Error(`Phoneme outside Capy's vocabulary: ${JSON.stringify(symbol)}`);
  }
  ids.push(vocab[symbol]);
}
if (ids.length < 2) throw new Error('G2P returned no phonemes');
ids.push(0);
const bytes = Buffer.alloc(ids.length * 8);
ids.forEach((id, index) => bytes.writeBigInt64LE(BigInt(id), index * 8));
await writeFile(output, bytes);
console.log(JSON.stringify({ phonemes, ids: ids.length }));
