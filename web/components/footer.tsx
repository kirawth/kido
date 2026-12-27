import Link from 'next/link';
import { site } from '@/lib/site';
import { Logo } from './logo';

const COLUMNS = [
  {
    title: 'Learn',
    links: [
      ['Introduction', '/docs'],
      ['First command', '/docs/start/first-command'],
      ['Guides', '/docs/guides/commands'],
      ['Developer console', '/docs/gyo/setup'],
    ],
  },
  {
    title: 'Coming from',
    links: [
      ['Poise', '/docs/migrating/poise'],
      ['Serenity', '/docs/migrating/serenity'],
      ['Seyfert', '/docs/migrating/seyfert'],
    ],
  },
  {
    title: 'Project',
    links: [
      ['GitHub', site.repository],
      ['API reference', 'https://docs.rs/kido'],
      ['crates.io', 'https://crates.io/crates/kido'],
      ['Roadmap', '/docs/roadmap'],
    ],
  },
] as const;

export function Footer() {
  return (
    <footer className="mx-auto w-full max-w-7xl px-5 lg:px-10 pt-14 pb-10 text-sm">
      <div className="grid grid-cols-2 gap-10 sm:grid-cols-[2fr_1fr_1fr_1fr]">
        <div className="col-span-2 sm:col-span-1">
          <Logo />
          <p className="mt-4 text-fd-muted-foreground">{site.tagline}</p>
        </div>
        {COLUMNS.map(({ title, links }) => (
          <nav key={title} aria-label={title}>
            <p className="font-semibold">{title}</p>
            <ul className="mt-3 space-y-2.5 text-fd-muted-foreground">
              {links.map(([name, url]) => (
                <li key={name}>
                  <Link href={url} className="hover:text-fd-foreground hover:underline">{name}</Link>
                </li>
              ))}
            </ul>
          </nav>
        ))}
      </div>
      <p className="mt-12 max-w-3xl border-t pt-6 leading-relaxed text-fd-muted-foreground">
        Built by <a href="https://h4sib.pro" className="underline">h4sib.pro</a>. Inspired by{' '}
        <a href="https://seyfert.dev" className="underline">Seyfert</a>. Kido is an independent project and is not
        affiliated with Seyfert or Discord. Free under MIT or Apache-2.0.
      </p>
    </footer>
  );
}
