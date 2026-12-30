import { readFile, writeFile } from 'node:fs/promises';
import { createInterface } from 'node:readline';
import { resolve, sep } from 'node:path';
import { pathToFileURL } from 'node:url';

async function loadPhonemizer(capy) {
  const g2p = new URL('vendor/makham-g2p/', capy);
  const { G2P } = await import(new URL('g2p.js', g2p));
  const dict = JSON.parse(await readFile(new URL('dict.json', g2p), 'utf8'));
  const vocab = JSON.parse(await readFile(new URL('model/vocab.json', capy), 'utf8'));
  const frontend = new G2P(dict);
  return text => {
    if (typeof text !== 'string' || !/^[\p{Script=Thai}\d\s]+$/u.test(text) || !/\p{Script=Thai}/u.test(text)) {
      return null;
    }
    const phonemes = frontend.convert(text);
    const ids = [0];
    for (const symbol of phonemes) {
      if (!Object.hasOwn(vocab, symbol)) return null;
      ids.push(vocab[symbol]);
    }
    if (ids.length < 2) return null;
    ids.push(0);
    return { phonemes, ids };
  };
}

const [text, output] = process.argv.slice(2);
if (text === '--server' && output) {
  const phonemize = await loadPhonemizer(pathToFileURL(resolve(output) + sep));
  console.log(JSON.stringify({ ready: true }));
  for await (const line of createInterface({ input: process.stdin, crlfDelay: Infinity })) {
    const result = phonemize(JSON.parse(line));
    console.log(JSON.stringify(result ? { ids: result.ids } : { ids: null }));
  }
} else {
  if (!text || !output) {
    console.error('Usage: node scripts/thai-g2p.mjs "Thai text" OUTPUT.i64');
    process.exit(1);
  }
  const phonemize = await loadPhonemizer(new URL('../.phase0/capy/docs/', import.meta.url));
  const result = phonemize(text);
  if (!result) throw new Error('Text must map to the Thai Capy vocabulary');
  const bytes = Buffer.alloc(result.ids.length * 8);
  result.ids.forEach((id, index) => bytes.writeBigInt64LE(BigInt(id), index * 8));
  await writeFile(output, bytes);
  console.log(JSON.stringify({ phonemes: result.phonemes, ids: result.ids.length }));
}
