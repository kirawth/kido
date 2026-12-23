import { Step, Steps } from 'fumadocs-ui/components/steps';
import defaultComponents from 'fumadocs-ui/mdx';
import type { MDXComponents } from 'mdx/types';
import { Coverage } from './coverage';

export function getMDXComponents(components?: MDXComponents) {
  return { ...defaultComponents, Coverage, Step, Steps, ...components } satisfies MDXComponents;
}

declare global {
  type MDXProvidedComponents = ReturnType<typeof getMDXComponents>;
}
