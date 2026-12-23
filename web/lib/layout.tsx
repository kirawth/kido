import type { BaseLayoutProps } from 'fumadocs-ui/layouts/shared';
import { Logo } from '@/components/logo';
import { site } from './site';

export const layoutOptions: BaseLayoutProps = {
  nav: { title: <Logo /> },
  githubUrl: site.repository,
  links: [
    { text: 'Docs', url: '/docs', active: 'nested-url' },
    { text: 'API reference', url: 'https://docs.rs/kido', external: true },
  ],
};
