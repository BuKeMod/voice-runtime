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
  const { fromDir } = await import(new URL('vendor/misaki-js/src/node.js', capy));
  const english = await fromDir()('us');

  function convert(text) {
    if (!/[a-zA-Z]/.test(text)) return frontend.convert(text);
    if (!/\p{Script=Thai}/u.test(text)) return english(text);

    // Keep English phrases together for contextual pronunciation.
    const parts = [];
    for (const span of text.split(/([a-zA-Z][a-zA-Z\d'’.-]*(?:\s+[a-zA-Z\d][a-zA-Z\d'’.-]*)*)/u)) {
      if (!/[\p{Script=Thai}a-zA-Z\d]/u.test(span)) continue;
      const part = /[a-zA-Z]/.test(span) ? english(span) : frontend.convert(span.trim());
      if (!part.trim()) return null;
      parts.push(part.trim());
    }
    return parts.join(' ');
  }

  return text => {
    if (typeof text !== 'string' || [...text].length > 500 ||
        !/^[\p{Script=Thai}a-zA-Z\d\s.,!?;:'’"()–—…-]+$/u.test(text) ||
        !/[\p{Script=Thai}a-zA-Z]/u.test(text)) return null;
    const phonemes = convert(text);
    if (!phonemes) return null;
    const ids = [0];
    for (const symbol of phonemes) {
      if (ids.length >= 511 || !Object.hasOwn(vocab, symbol)) return null;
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
    let result;
    try {
      result = phonemize(JSON.parse(line));
    } catch {
      // Reject this request without exposing the input or killing the worker.
      result = null;
    }
    console.log(JSON.stringify(result ? { ids: result.ids } : { ids: null }));
  }
} else {
  if (!text || !output) {
    console.error('Usage: node scripts/thai-g2p.mjs "Thai or English text" OUTPUT.i64');
    process.exit(1);
  }
  const phonemize = await loadPhonemizer(new URL('../.phase0/capy/docs/', import.meta.url));
  const result = phonemize(text);
  if (!result) throw new Error('Text must map to the Capy vocabulary');
  const bytes = Buffer.alloc(result.ids.length * 8);
  result.ids.forEach((id, index) => bytes.writeBigInt64LE(BigInt(id), index * 8));
  await writeFile(output, bytes);
  console.log(JSON.stringify({ phonemes: result.phonemes, ids: result.ids.length }));
}
