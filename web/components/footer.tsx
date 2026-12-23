import Link from 'next/link';
import { site } from '@/lib/site';

export function Footer() {
  return (
    <footer className="mx-auto w-full max-w-6xl px-5 py-10 text-sm text-fd-muted-foreground">
      <nav aria-label="Footer" className="flex flex-wrap gap-x-6 gap-y-3 text-fd-foreground">
        <Link href="/docs" className="hover:underline">Docs</Link>
        <a href="https://docs.rs/kido" className="hover:underline">API reference</a>
        <a href={site.repository} className="hover:underline">GitHub</a>
        <a href="https://crates.io/crates/kido" className="hover:underline">crates.io</a>
      </nav>
      <p className="mt-6 max-w-2xl leading-relaxed">
        Built by <a href="https://h4sib.pro" className="underline">h4sib.pro</a>. Inspired by{' '}
        <a href="https://seyfert.dev" className="underline">Seyfert</a>. Kido is an independent project and is not
        affiliated with Seyfert or Discord. Free under MIT or Apache-2.0.
      </p>
    </footer>
  );
}
