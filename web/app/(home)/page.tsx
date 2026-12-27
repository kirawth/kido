import { ServerCodeBlock } from 'fumadocs-ui/components/codeblock.rsc';
import Link from 'next/link';
import type { ReactNode } from 'react';
import { ClusterDemo } from '@/components/cluster-demo';
import { BotAvatar, Channel, Message, UserAvatar } from '@/components/discord';
import { Install } from '@/components/install';
import { SpokenCommand } from '@/components/spoken-command';
import { type Step, TicketTour } from '@/components/ticket-tour';
import { benchmark } from '@/lib/benchmarks';
import { mistake } from '@/lib/mistakes';
import { sample } from '@/lib/repository';
import { site } from '@/lib/site';

const LANDING = 'web/samples/src/landing.rs';
const TOUR = 'web/samples/src/tour.rs';

function Code({ code, title }: { code: string; title?: string }) {
  return (
    <ServerCodeBlock code={code} lang="rust" codeblock={{ title, className: 'my-0 rounded-lg shadow-none' }} />
  );
}

function Intro({ title, children }: { title: string; children: ReactNode }) {
  return (
    <>
      <h2 className="max-w-4xl text-[clamp(2rem,5vw,3.5rem)] leading-[1.02] font-extrabold tracking-tight text-balance">
        {title}
      </h2>
      <div className="mt-5 max-w-2xl text-lg leading-relaxed text-fd-muted-foreground">{children}</div>
    </>
  );
}

function Section({ title, text, children }: { title: string; text: ReactNode; children: ReactNode }) {
  return (
    <section className="mx-auto w-full max-w-7xl px-5 lg:px-10 py-16 sm:py-24">
      <Intro title={title}>{text}</Intro>
      <div className="mt-10">{children}</div>
    </section>
  );
}

/** Strokes like those of the logo that come from all sides and meet where the command is spoken. */
const STROKES = [
  [8, 'fill-yellow'],
  [52, 'fill-[#262145]'],
  [97, 'fill-[#2e2856]'],
  [141, 'fill-violet'],
  [188, 'fill-[#262145]'],
  [229, 'fill-[#262145]'],
  [274, 'fill-[#2e2856] lg:fill-yellow'],
  [318, 'fill-[#262145]'],
] as const;

function Strokes() {
  return (
    <svg
      aria-hidden
      viewBox="-500 -500 1000 1000"
      className="pointer-events-none absolute top-1/2 left-1/2 w-[max(130vw,1500px)] max-w-none -translate-x-1/2 -translate-y-1/2 lg:w-[1700px]"
    >
      {STROKES.map(([angle, color], index) => (
        <g key={angle} transform={`rotate(${angle})`}>
          <polygon
            points="70,0 150,-46 620,-46 620,46 150,46"
            className={`converge ${color}`}
            style={{ animationDelay: `${index * 45}ms` }}
          />
        </g>
      ))}
    </svg>
  );
}

function Hero() {
  return (
    <section className="dark relative overflow-hidden bg-ink text-fd-foreground">
      <div className="mx-auto grid w-full max-w-7xl grid-cols-1 items-center gap-14 px-5 lg:px-10 pt-16 pb-24 sm:pt-24 lg:min-h-[min(46rem,calc(100svh-3.5rem))] lg:grid-cols-[minmax(0,6fr)_minmax(0,5fr)] lg:py-20">
        <div className="relative z-10">
          <h1 className="text-[clamp(3.1rem,13vw,6.5rem)] lg:text-[clamp(4rem,7.2vw,6.5rem)] leading-[0.9] font-black tracking-tight">
            Speak the command.
          </h1>
          <p className="mt-7 max-w-lg text-xl leading-relaxed text-[#d6d2ec]">
            Kido is a Rust framework for Discord bots. Commands, buttons and forms are plain structs, and the compiler
            checks how they fit together.
          </p>
          <div className="mt-9 flex flex-wrap items-center gap-4">
            <Link
              href="/docs/start/first-command"
              className="stroke flex h-13 items-center bg-yellow pr-12 pl-6 font-semibold text-ink hover:bg-white"
            >
              Write your first command
            </Link>
            <Install />
          </div>
        </div>
        <div className="relative">
          <Strokes />
          <div className="relative h-88">
            <SpokenCommand />
          </div>
        </div>
      </div>
    </section>
  );
}

function OneCommand() {
  const parts = [
    ['The struct', 'is the command. Its name in Discord follows from its name in Rust.'],
    ['The comments', 'are the descriptions that people see while they type.'],
    ['The fields', 'are the options. A User arrives as a User, with nothing left to look up.'],
  ] as const;
  return (
    <Section
      title="That was the whole command"
      text="Kido registers it with Discord, reads what somebody picked, and hands you the values."
    >
      <div className="grid grid-cols-1 gap-8 lg:grid-cols-[minmax(0,7fr)_minmax(0,4fr)] lg:gap-14">
        <Code title="src/main.rs" code={sample(LANDING, 'command')} />
        <dl className="flex flex-col justify-between gap-8 lg:py-4">
          {parts.map(([part, does]) => (
            <div key={part} className="border-t-4 border-fd-foreground pt-4">
              <dt className="text-2xl font-bold">{part}</dt>
              <dd className="mt-1.5 leading-relaxed text-fd-muted-foreground">{does}</dd>
            </div>
          ))}
        </dl>
      </div>
    </Section>
  );
}

function Tour() {
  const step = (name: string, region: string, text: string): Step => ({
    name,
    text,
    code: <Code code={sample(TOUR, region)} />,
  });
  return (
    <div className="border-y bg-fd-card">
      <Section
        title="Click through a ticket bot"
        text="Buttons and forms work the same way as commands do. Use the bot, and see the code that runs."
      >
        <TicketTour
          steps={[
            step('Panel', 'panel', 'The command posts a message with a button. The button comes from the struct that handles it, so the two cannot drift apart.'),
            step('Form', 'form', 'Pressing the button opens a form. Its fields are the fields of a struct as well.'),
            step('Ticket', 'thread', 'What was typed arrives as values. The new button remembers who opened the ticket.'),
            step('Close', 'close', 'The owner travels in the button’s custom ID, so this still works after a restart. Anybody can send any ID, so the code checks who pressed.'),
          ]}
        />
      </Section>
    </div>
  );
}

function Compiler() {
  const errors = [
    mistake('missing_description', 'describe this option'),
    mistake('component_pattern', '`id` is not in the pattern'),
    mistake('limits', 'this has to be from 1 to 6000'),
  ];
  return (
    <section className="slant my-10 bg-violet text-white">
      <div className="mx-auto grid w-full max-w-7xl grid-cols-1 items-center gap-10 px-5 lg:px-10 py-28 sm:py-36 lg:grid-cols-[minmax(0,4fr)_minmax(0,6fr)] lg:gap-16">
        <div>
          <h2 className="text-[clamp(2rem,5vw,3.5rem)] leading-[1.02] font-extrabold tracking-tight text-balance">
            Mistakes show up before Discord sees them
          </h2>
          <p className="mt-5 text-lg leading-relaxed">
            A missing description, a value that a button would lose, a limit that Discord does not allow: the build
            stops, points at the spot, and says what to write.
          </p>
        </div>
        <figure className="overflow-hidden rounded-lg bg-ink">
          <figcaption className="px-5 pt-4 font-mono text-sm text-[#a99fe8]">cargo build</figcaption>
          <pre className="overflow-x-auto p-5 font-mono text-[0.82rem] leading-relaxed">
            {errors.map((error) => (
              <code key={error} className="mb-5 block last:mb-0">
                {error.split('\n').map((line, index) => (
                  <span key={line} className="block">
                    {index === 0 ? <CompilerMessage text={line} /> : <CompilerLine text={line} />}
                  </span>
                ))}
              </code>
            ))}
          </pre>
        </figure>
      </div>
    </section>
  );
}

function CompilerMessage({ text }: { text: string }) {
  return (
    <b>
      <span className="text-[#ff9d8f]">error</span>
      {text.slice('error'.length)}
    </b>
  );
}

function CompilerLine({ text }: { text: string }) {
  const [, gutter = '', rest = ''] = /^(\s*(?:\d+ )?\s*(?:\||-->)?)(.*)$/.exec(text) ?? [];
  return (
    <>
      <span className="text-[#a99fe8]">{gutter}</span>
      <span className={/^[\s^]*$/.test(rest) ? 'text-[#ff9d8f]' : undefined}>{rest}</span>
    </>
  );
}

const MEASURES = [
  { title: 'Events per second', hint: 'More is better', bars: benchmark('**Every event has a handler**') },
  { title: 'Time to answer /ping', hint: 'Less is better', bars: benchmark('## From an interaction to its answer') },
  { title: 'Memory for 1,000 servers', hint: 'Less is better', bars: benchmark('## Memory of the cache') },
];

function Benchmarks() {
  return (
    <Section
      title="Measured, including where it loses"
      text={
        <>
          The same small bots, the same work, one laptop. The{' '}
          <a href={`${site.repository}/tree/main/benches`} className="underline">code, method and raw numbers</a> are in
          the repository, so you can run them yourself.
        </>
      }
    >
      <div className="grid grid-cols-1 gap-x-12 gap-y-14 lg:grid-cols-3">
        {MEASURES.map(({ title, hint, bars }) => (
          <div key={title}>
            <h3 className="text-xl font-bold">{title}</h3>
            <p className="text-sm text-fd-muted-foreground">{hint}</p>
            <dl className="mt-5 space-y-4">
              {bars.map(({ name, value, share }) => (
                <div key={name}>
                  <div className="flex items-baseline justify-between gap-4 text-sm">
                    <dt className={name.startsWith('Kido') ? 'font-bold' : undefined}>{name}</dt>
                    <dd className="shrink-0 font-semibold tabular-nums">{value}</dd>
                  </div>
                  <div
                    aria-hidden
                    className={`mt-1.5 h-4 [clip-path:polygon(0_0,calc(100%-0.5rem)_0,100%_50%,calc(100%-0.5rem)_100%,0_100%)] ${name.startsWith('Kido') ? 'bg-amber dark:bg-yellow' : 'bg-fd-border'}`}
                    style={{ width: `${share * 100}%` }}
                  />
                </div>
              ))}
            </dl>
          </div>
        ))}
      </div>
      <p className="mt-10 max-w-3xl border-l-4 border-violet pl-5 leading-relaxed text-fd-muted-foreground">
        Twilight without tasks needs less processor time for each event. Kido uses the least memory only if you choose
        which fields to keep: with whole members, it uses the most.
      </p>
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
      <div className="grid grid-cols-1 gap-px overflow-hidden rounded-lg border bg-fd-border lg:grid-cols-2">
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

function Scaling() {
  return (
    <div className="border-y bg-fd-card">
      <Section
        title="Kill a process. The bot stays."
        text={
          <>
            A large bot can run in several processes that share shards, sessions and rate limits through Redis. When one
            dies, the others continue where it stopped. Here that is sped up: by default, they wait ten seconds.
          </>
        }
      >
        <ClusterDemo />
        <p className="mt-6">
          <Link href="/docs/guides/scaling" className="font-medium underline">
            Run your bot in several processes
          </Link>
        </p>
      </Section>
    </div>
  );
}

const GUIDES = [
  ['commands', 'Commands', 'Slash commands, context menus and prefixes from one struct'],
  ['subcommands', 'Subcommands', 'Groups of commands as enums'],
  ['components', 'Components', 'Buttons, menus and layouts, all 24 kinds'],
  ['modals', 'Forms', 'Inputs that arrive as typed values'],
  ['middleware', 'Middleware', 'Checks and cooldowns that pass data to your code'],
  ['errors', 'Errors', 'One place that decides what people see'],
  ['events', 'Events', 'Only what you handle is read, and shards start by themselves'],
  ['cache', 'Cache', 'You choose what is kept, and for how long'],
  ['redis', 'Redis', 'The same cache, kept across restarts'],
  ['config', 'Settings file', 'Change prefixes and status without a compiler'],
  ['http', 'Over HTTP', 'Interactions and webhook events for your web server'],
  ['oauth2', 'Log in with Discord', 'OAuth2 for a dashboard or linked roles'],
  ['activities', 'Activities', 'Launch them and see who takes part'],
  ['scaling', 'Several processes', 'Updates and crashes without a gap'],
  ['raw-api', 'Raw API', 'New endpoints before Kido has a method for them'],
  ['plugins', 'Plugins', 'Everything that gyo does, yours can do'],
  ['testing', 'Testing', 'Handlers tested without Discord'],
] as const;

function Guides() {
  return (
    <Section title="What else is in it" text="Every guide has code that is compiled on each change.">
      <ul className="grid grid-cols-1 border-t sm:grid-cols-2 sm:gap-x-12 lg:grid-cols-3">
        {GUIDES.map(([page, name, text]) => (
          <li key={page} className="border-b">
            <Link href={`/docs/guides/${page}`} className="group block h-full py-5">
              <span className="text-lg font-bold group-hover:underline">{name}</span>
              <span className="mt-1 block leading-relaxed text-fd-muted-foreground">{text}</span>
            </Link>
          </li>
        ))}
      </ul>
    </Section>
  );
}

function Closing() {
  return (
    <section className="mt-10 bg-yellow pt-28 pb-20 text-ink [clip-path:polygon(0_4rem,100%_0,100%_100%,0_100%)]">
      <div className="mx-auto flex w-full max-w-7xl flex-col gap-8 px-5 lg:px-10 lg:flex-row lg:items-center lg:justify-between">
        <h2 className="text-[clamp(2.5rem,7vw,5rem)] leading-[0.95] font-black tracking-tight">Say something back.</h2>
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
      <Tour />
      <Compiler />
      <Benchmarks />
      <Comparison />
      <CacheControl />
      <Scaling />
      <Console />
      <Guides />
      <Closing />
    </main>
  );
}
