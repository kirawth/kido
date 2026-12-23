import path from 'node:path';
import { createMDX } from 'fumadocs-mdx/next';

const withMDX = createMDX();

/** @type {import('next').NextConfig} */
const config = {
  output: 'export',
  reactStrictMode: true,
  // The code samples and the logo are in the repository around this folder.
  turbopack: { root: path.join(import.meta.dirname, '..') },
};

export default withMDX(config);
