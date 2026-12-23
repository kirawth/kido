import { ServerCodeBlock } from 'fumadocs-ui/components/codeblock.rsc';
import Link from 'next/link';
import type { ReactNode } from 'react';
import { BotAvatar, Channel, Message, UserAvatar } from '@/components/discord';
import { Install } from '@/components/install';
import { sample } from '@/lib/repository';
import { site } from '@/lib/site';

const LANDING = 'web/samples/src/landing.rs';

function Code({ code, title }: { code: string; title?: string }) {
  return (
    <ServerCodeBlock code={code} lang="rust" codeblock={{ title, className: 'my-0 rounded-none shadow-none' }} />
  );
}

function Section({ title, text, children }: { title: string; text: ReactNode; children: ReactNode }) {
  return (
    <section className="mx-auto w-full max-w-6xl px-5 py-14 sm:py-20">
      <h2 className="max-w-3xl text-3xl font-extrabold text-balance sm:text-5xl">{title}</h2>
      <div className="mt-5 max-w-2xl text-lg leading-relaxed text-fd-muted-foreground">{text}</div>
      <div className="mt-9">{children}</div>
    </section>
  );
}

function Hero() {
  return (
    <section className="mx-auto grid w-full max-w-6xl grid-cols-1 items-center gap-10 px-5 py-14 sm:py-24 lg:grid-cols-[minmax(0,3fr)_minmax(0,2fr)]">
      <div>
        <h1 className="text-[clamp(3.1rem,14vw,6.75rem)] leading-[0.92] font-black tracking-tight">
          Speak the command.
        </h1>
        <p className="mt-8 max-w-xl text-xl leading-relaxed text-fd-muted-foreground">
          Kido is a Rust framework for Discord bots in which commands, buttons and forms are plain structs, so the
          compiler checks how they fit together.
        </p>
        <div className="mt-9 flex flex-wrap items-center gap-4">
          <Install />
          <Link
            href="/docs/start/first-command"
            className="stroke flex h-13 items-center bg-fd-primary pr-12 pl-6 font-semibold text-fd-primary-foreground"
          >
            Write your first command
          </Link>
        </div>
      </div>
      <div className="hidden lg:block">
        <img src="/brand/kido-mark-light.svg" alt="" width={440} height={440} className="dark:hidden" />
        <img src="/brand/kido-mark-dark.svg" alt="" width={440} height={440} className="hidden dark:block" />
      </div>
    </section>
  );
}

function OneCommand() {
  return (
    <Section
      title="A command is a struct"
      text="Its fields are the options and its comments are the descriptions users see. Kido registers it with Discord, reads what the user picked, and hands you the values."
    >
      <div className="grid grid-cols-1 gap-px border bg-fd-border lg:grid-cols-[minmax(0,3fr)_minmax(0,2fr)]">
        <Code code={sample(LANDING, 'command')} />
        <Channel label="The answer in Discord">
          <Message user="Whoami" avatar={<BotAvatar />} bot above={<>rin used <b>/whois</b></>}>
            <div className="mt-1 max-w-80 rounded border-l-4 border-[#ffd23f] bg-[#2b2d31] p-3">
              <p className="font-semibold text-white">rin</p>
              <dl className="mt-2 flex flex-wrap gap-x-6 gap-y-2 text-sm">
                <div>
                  <dt className="font-semibold text-white">ID</dt>
                  <dd>700000000000000000</dd>
                </div>
                <div>
                  <dt className="font-semibold text-white">Joined Discord</dt>
                  <dd>
                    <span className="rounded-sm bg-[#3f4147] px-0.5">6 years ago</span>
                  </dd>
                </div>
              </dl>
            </div>
          </Message>
        </Channel>
      </div>
    </Section>
  );
}

function TypedComponents() {
  const id = [
    ['ticket', 'text-fd-foreground'],
    ['close', 'text-fd-foreground'],
    ['700000000000000000', 'bg-yellow text-ink px-1'],
  ] as const;
  return (
    <Section
      title="Buttons that remember"
      text="A button’s values travel in its custom ID. Kido writes the ID and reads it back into the same struct, so there is no string to take apart, and old buttons still work after a restart."
    >
      <div className="grid grid-cols-1 gap-6 lg:grid-cols-[minmax(0,2fr)_minmax(0,3fr)]">
        <div className="flex flex-col gap-6">
          <Code title="Make the button" code={sample(LANDING, 'button')} />
          <div className="border-l-8 border-amber py-1 pl-5 dark:border-violet">
            <p className="text-sm text-fd-muted-foreground">The custom ID that Discord keeps</p>
            <p className="mt-2 font-mono text-sm break-all">
              {id.map(([part, color], index) => (
                <span key={part}>
                  {index > 0 && ':'}
                  <span className={color}>{part}</span>
                </span>
              ))}
            </p>
          </div>
          <p className="leading-relaxed text-fd-muted-foreground">
            Users can send any ID they like, so the handler checks who clicked. Kido cannot know who may close a
            ticket, and says so in its <Link href="/docs/guides/components" className="underline">guide</Link>.
          </p>
        </div>
        <Code title="Handle the click" code={sample(LANDING, 'component')} />
      </div>
    </Section>
  );
}

function Comparison() {
  return (
    <Section
      title="The same command, twice"
      text="Poise is a good framework with years of use behind it, and there a command is a function. In Kido it is a type, which is why buttons and forms can work the same way as commands do."
    >
      <div className="grid grid-cols-1 gap-6 lg:grid-cols-2">
        <Code title="Poise" code={sample('benches/compare/src/poise_ban.rs', 'ban')} />
        <Code title="Kido" code={sample('web/samples/src/migrating.rs', 'ban')} />
      </div>
      <p className="mt-6">
        <Link href="/docs/migrating/poise" className="font-medium underline">
          What changes when you move from Poise
        </Link>
      </p>
    </Section>
  );
}

const FIELDS = ['user', 'nick', 'avatar', 'banner', 'roles', 'joined_at', 'premium_since', 'pending', 'flags'];

function CacheControl() {
  return (
    <Section
      title="Keep only what you read"
      text="Nothing is cached until you ask for it. Then you choose what to keep, how much, for how long, and which fields. The same lines work with Redis, so a restart does not start from nothing."
    >
      <div className="grid grid-cols-1 gap-6 lg:grid-cols-[minmax(0,3fr)_minmax(0,2fr)]">
        <Code code={sample(LANDING, 'cache')} />
        <div>
          <p className="text-sm text-fd-muted-foreground">One of these fields stays in memory for each member</p>
          <ul className="mt-4 space-y-1.5 font-mono text-sm">
            {FIELDS.map((field) =>
              field === 'roles' ? (
                <li key={field} className="stroke w-full bg-yellow px-3 py-2 font-semibold text-ink">
                  {field}
                </li>
              ) : (
                <li key={field} className="px-3 py-1 text-fd-muted-foreground line-through">
                  {field}
                </li>
              ),
            )}
          </ul>
        </div>
      </div>
    </Section>
  );
}

function Console() {
  return (
    <Section
      title="gyo looks inside a running bot"
      text={
        <>
          An owner-only console, in a crate of its own. Run a script, watch events and requests, or open
          a file, all from the chat. Only the user IDs of owners count, secrets are hidden, and shell access stays off
          until you turn it on.
        </>
      }
    >
      <div className="grid grid-cols-1 gap-px border bg-fd-border lg:grid-cols-2">
        <div className="flex flex-col justify-center gap-5 bg-fd-background p-5 sm:p-8">
          <Code code={sample(LANDING, 'gyo')} />
          <p>
            <Link href="/docs/gyo/setup" className="font-medium underline">
              Set up gyo
            </Link>
          </p>
        </div>
        <Channel label="A script and its answer in Discord">
          <Message user="rin" avatar={<UserAvatar name="rin" />}>
            <p className="break-words">!g rest.get(&quot;/gateway/bot&quot;).session_start_limit</p>
          </Message>
          <Message user="Whoami" avatar={<BotAvatar />} bot>
            <pre className="mt-1 rounded border border-[#1e1f22] bg-[#2b2d31] p-2 font-mono text-[0.8rem] whitespace-pre-wrap">
              {'{ max_concurrency: 1, remaining: 998, reset_after: 14400000, total: 1000 }'}
            </pre>
            <p className="mt-1.5 text-xs text-[#b5bac1]">eval · 212 ms</p>
          </Message>
        </Channel>
      </div>
    </Section>
  );
}

function Closing() {
  return (
    <section className="mt-10 bg-yellow pt-24 pb-16 text-ink [clip-path:polygon(0_3.5rem,100%_0,100%_100%,0_100%)]">
      <div className="mx-auto flex w-full max-w-6xl flex-col gap-8 px-5 lg:flex-row lg:items-center lg:justify-between">
        <h2 className="text-4xl font-black sm:text-5xl">Say something back.</h2>
        <div className="flex flex-wrap items-center gap-6">
          <Install />
          <a href={site.repository} className="font-semibold underline">
            Source on GitHub
          </a>
        </div>
      </div>
    </section>
  );
}

export default function Home() {
  return (
    <main className="flex-1">
      <Hero />
      <OneCommand />
      <TypedComponents />
      <Comparison />
      <CacheControl />
      <Console />
      <Closing />
    </main>
  );
}
