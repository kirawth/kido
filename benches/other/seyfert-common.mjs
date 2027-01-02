import http from 'node:http';
import https from 'node:https';

import seyfert from 'seyfert';

// Seyfert only connects with TLS and to port 443. The stand-in has neither, for none of the libraries.
https.request = (options) => http.request({ ...options, port: new URL(process.env.BENCH_GATEWAY).port });

export const { ApiHandler, Client, Command, Declare, createEvent } = seyfert;

/** A client that talks to the stand-in for Discord. */
export function client(intents) {
  const token = process.env.DISCORD_TOKEN;
  const client = new Client({
    getRC: () => ({ token, intents, locations: { base: '.' } }),
  });
  client.setServices({ rest: new ApiHandler({ token, domain: process.env.BENCH_API }) });
  return client;
}
