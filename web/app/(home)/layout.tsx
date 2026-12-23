import { HomeLayout } from 'fumadocs-ui/layouts/home';
import type { ReactNode } from 'react';
import { Footer } from '@/components/footer';
import { layoutOptions } from '@/lib/layout';

export default function Layout({ children }: { children: ReactNode }) {
  return (
    <HomeLayout {...layoutOptions}>
      {children}
      <Footer />
    </HomeLayout>
  );
}
