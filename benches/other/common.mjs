// What the JavaScript bots share: how to tell the runner that they are done.

const expected = Number(process.env.BENCH_EXPECTED);
const guilds = Number(process.env.BENCH_GUILDS);
let started;
let filled = 0;
let handled = 0;

export const KINDS = [
  'MESSAGE_CREATE', 'MESSAGE_UPDATE', 'MESSAGE_DELETE', 'MESSAGE_REACTION_ADD', 'MESSAGE_REACTION_REMOVE', 'TYPING_START',
  'PRESENCE_UPDATE', 'GUILD_MEMBER_ADD', 'GUILD_MEMBER_UPDATE', 'GUILD_MEMBER_REMOVE', 'VOICE_STATE_UPDATE', 'CHANNEL_UPDATE',
  'GUILD_ROLE_UPDATE',
];

/** Counts an event of the gateway, and prints the processor time after the last one. */
export function count(kind) {
  if (kind === 'GUILD_CREATE') {
    filled += 1;
    // The cache is written after this, so give it a moment.
    if (filled === guilds) setTimeout(begin, 2000);
  } else if (started && KINDS.includes(kind)) {
    handled += 1;
    if (handled === expected) {
      // Everything about the last event is over in the next turn of the event loop.
      setImmediate(() => {
        const used = process.cpuUsage(started);
        console.log(`done ${used.user + used.system}`);
      });
    }
  }
}

function begin() {
  globalThis.gc?.();
  console.log(`filled ${process.memoryUsage().rss}`);
  started = process.cpuUsage();
}
