import type { NextConfig } from "next";

const nextConfig: NextConfig = {
  reactStrictMode: true,
  images: {
    unoptimized: true,
  },
  async rewrites() {
    return [
      { source: "/docs.md", destination: "/md/docs" },
      { source: "/about.md", destination: "/md/about" },
      { source: "/compare.md", destination: "/md/compare" },
      { source: "/changelog.md", destination: "/md/changelog" },
      {
        source: "/engineering/:slug.md",
        destination: "/md/engineering/:slug",
      },
      {
        source: "/docs/playbooks/:slug.md",
        destination: "/md/docs/playbooks/:slug",
      },
      { source: "/docs/:slug.md", destination: "/md/docs/:slug" },
      {
        source: "/integrations/:slug.md",
        destination: "/md/integrations/:slug",
      },
    ];
  },
};

export default nextConfig;
