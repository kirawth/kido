// Seyfert with its cache and a handler for every event of the mix.
import { KINDS, count } from './common.mjs';
import { client, createEvent } from './seyfert-common.mjs';

const bot = client(0x3ffffff);
bot.events.set([
  ...KINDS.map((kind) => createEvent({
    data: { name: kind.toLowerCase().replace(/_(.)/g, (_, letter) => letter.toUpperCase()), once: false },
    run() {},
  })),
  // Counted like with discord.js.
  createEvent({ data: { name: 'raw', once: false }, run: (packet) => count(packet.t) }),
]);
await bot.start();
console.log('ready');
