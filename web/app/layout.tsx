import type { Metadata, Viewport } from 'next';
import { Archivo, JetBrains_Mono } from 'next/font/google';
import type { ReactNode } from 'react';
import { Provider } from '@/components/provider';
import { site } from '@/lib/site';
import './global.css';

const text = Archivo({ subsets: ['latin'], axes: ['wdth'], variable: '--font-text' });
const code = JetBrains_Mono({ subsets: ['latin'], variable: '--font-code' });

export const metadata: Metadata = {
  metadataBase: new URL(site.url),
  title: { default: `${site.name}, a Discord bot framework for Rust`, template: `%s | ${site.name}` },
  description: site.description,
  icons: { icon: '/brand/kido-icon.svg' },
  openGraph: { siteName: site.name, type: 'website', images: '/og/home.png' },
  twitter: { card: 'summary_large_image' },
};

export const viewport: Viewport = {
  themeColor: [
    { media: '(prefers-color-scheme: light)', color: '#ffffff' },
    { media: '(prefers-color-scheme: dark)', color: '#15122b' },
  ],
};

export default function Layout({ children }: { children: ReactNode }) {
  return (
    <html lang="en" className={`${text.variable} ${code.variable}`} suppressHydrationWarning>
      <body className="flex min-h-screen flex-col">
        <Provider>{children}</Provider>
      </body>
    </html>
  );
}
