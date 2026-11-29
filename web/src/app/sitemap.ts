import type { MetadataRoute } from "next";

export default function sitemap(): MetadataRoute.Sitemap {
  return [
    {
      url: "https://hoja.crafter.run",
      lastModified: new Date("2026-11-29T00:00:00.000Z"),
      changeFrequency: "weekly",
      priority: 1,
    },
  ];
}
