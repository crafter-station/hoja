import type { MetadataRoute } from "next";

export default function robots(): MetadataRoute.Robots {
  return {
    rules: [
      {
        userAgent: [
          "GPTBot",
          "OAI-SearchBot",
          "ChatGPT-User",
          "ClaudeBot",
          "Claude-SearchBot",
          "Claude-User",
          "PerplexityBot",
          "Perplexity-User",
          "Google-Extended",
          "Bingbot",
          "*",
        ],
        allow: "/",
      },
    ],
    sitemap: "https://hoja.crafter.run/sitemap.xml",
    host: "https://hoja.crafter.run",
  };
}
