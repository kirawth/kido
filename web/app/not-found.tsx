import { HomeLayout } from 'fumadocs-ui/layouts/home';
import type { Metadata } from 'next';
import Link from 'next/link';
import { layoutOptions } from '@/lib/layout';

export const metadata: Metadata = { title: 'Page not found' };

export default function NotFound() {
  return (
    <HomeLayout {...layoutOptions}>
      <main className="mx-auto flex w-full max-w-6xl flex-1 flex-col items-start justify-center gap-6 px-5 py-20">
        <h1 className="text-5xl font-extrabold sm:text-7xl">Unknown command.</h1>
        <p className="text-lg text-fd-muted-foreground">There is no page at this address.</p>
        <nav aria-label="Other pages" className="flex gap-6 font-medium underline">
          <Link href="/">Home</Link>
          <Link href="/docs">Docs</Link>
        </nav>
      </main>
    </HomeLayout>
  );
}
