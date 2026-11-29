import type { MetadataRoute } from "next";

export default function sitemap(): MetadataRoute.Sitemap {
  const updated = new Date("2026-11-29T00:00:00.000Z");
  return [
    {
      url: "https://hoja.crafter.run",
      lastModified: updated,
      changeFrequency: "weekly",
      priority: 1,
    },
    {
      url: "https://hoja.crafter.run/docs",
      lastModified: updated,
      changeFrequency: "weekly",
      priority: 0.9,
    },
    {
      url: "https://hoja.crafter.run/about",
      lastModified: updated,
      changeFrequency: "monthly",
      priority: 0.8,
    },
  ];
}
