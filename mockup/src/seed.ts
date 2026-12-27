import type { Item, Kind, Person, Share } from "./types";

const KB = 1e3, MB = 1e6, GB = 1e9;

export const ME = "me";
export const DISK_TOTAL = 500 * GB;

export const people: Person[] = [
  { id: ME, name: "You", email: "you@attic.example" },
  { id: "claire", name: "Claire Morvan", email: "claire@attic.example" },
  { id: "yanis", name: "Yanis Benali", email: "yanis@attic.example" },
  { id: "jo", name: "Jo Lefèvre", email: "jo@attic.example" },
];

const ago = (days: number, h = 0) => new Date(Date.now() - days * 864e5 - h * 36e5).toISOString();

type Extra = Partial<Pick<Item, "ownerId" | "starred" | "trashedAt" | "shares" | "link" | "backedUp">>;
const f = (id: string, parentId: string | null, name: string, kind: Kind, size: number, days: number, x: Extra = {}): Item => ({
  id, parentId, name, kind, size, modified: ago(days, 1), ownerId: ME, starred: false,
  trashedAt: null, shares: [], link: null, backedUp: true, ...x,
});
const s = (personId: string, role: Share["role"] = "read"): Share => ({ personId, role });

export const seed: Item[] = [
  f("home", null, "Home", "folder", 0, 2, { shares: [s("claire", "edit")] }),
  f("photos", null, "Photos", "folder", 0, 1, { starred: true }),
  f("club", null, "Neighbourhood association", "folder", 0, 3, { shares: [s("yanis", "edit"), s("jo")] }),
  f("admin", null, "Paperwork", "folder", 0, 12),
  f("videos", null, "Videos", "folder", 0, 40),
  f("budget", null, "Budget 2027.ods", "spreadsheet", 84 * KB, 0, { starred: true, shares: [s("claire", "edit")], backedUp: false }),
  f("recipe", null, "Grandma’s galette des rois.odt", "document", 38 * KB, 1),
  f("cv", null, "CV December.pdf", "pdf", 212 * KB, 4, { link: { token: "k7Rm2q", expires: ago(-14), password: false } }),
  f("old-computer", null, "Old computer.tar.zst", "archive", 61 * GB, 210),
  f("podcast", null, "Local radio interview.flac", "audio", 340 * MB, 18),

  f("works", "home", "Bathroom works", "folder", 0, 2),
  f("quote1", "works", "Plumbing quote.pdf", "pdf", 480 * KB, 9),
  f("quote2", "works", "Tiling quote.pdf", "pdf", 390 * KB, 7),
  f("plan", "works", "Measured plan.png", "image", 2.1 * MB, 6),
  f("tracking", "works", "Expense tracking.ods", "spreadsheet", 46 * KB, 2, { starred: true }),
  f("insurance", "home", "Home insurance.pdf", "pdf", 1.2 * MB, 64),
  f("garden", "home", "Vegetable garden plan.odt", "document", 52 * KB, 31),

  f("brittany", "photos", "Brittany, August", "folder", 0, 120, { shares: [s("claire")] }),
  f("p1", "brittany", "Pointe du Raz.jpg", "image", 6.4 * MB, 128),
  f("p2", "brittany", "Low tide.jpg", "image", 5.8 * MB, 127),
  f("p3", "brittany", "Lighthouse at sunset.jpg", "image", 7.1 * MB, 127, { starred: true }),
  f("p4", "brittany", "Coastal path.jpg", "image", 6.9 * MB, 126),
  f("p5", "brittany", "Douarnenez harbour.jpg", "image", 5.2 * MB, 125),
  f("p6", "photos", "First snow.jpg", "image", 4.9 * MB, 1, { backedUp: false }),
  f("p7", "photos", "Photos 2015 to 2025.zip", "archive", 23 * GB, 95),
  f("raw", "photos", "Scanned film.tiff", "image", 74 * GB, 300),

  f("minutes", "club", "Minutes of 18 December.odt", "document", 61 * KB, 3, { ownerId: "yanis" }),
  f("members", "club", "Memberships.ods", "spreadsheet", 118 * KB, 5),
  f("meeting", "club", "General meeting.odp", "presentation", 8.4 * MB, 21, { ownerId: "jo" }),
  f("poster", "club", "Car boot sale poster.png", "image", 11 * MB, 16),

  f("tax", "admin", "Tax notice 2026.pdf", "pdf", 320 * KB, 110),
  f("contract", "admin", "Employment contract.pdf", "pdf", 890 * KB, 400),
  f("diploma", "admin", "Diploma.pdf", "pdf", 1.9 * MB, 700),

  f("v1", "videos", "Sam’s wedding.mkv", "video", 58 * GB, 180),
  f("v2", "videos", "End-of-year show.mp4", "video", 31 * GB, 170),

  f("old1", null, "Draft letter.odt", "document", 22 * KB, 8, { trashedAt: ago(5) }),
  f("old2", null, "Screenshot.png", "image", 900 * KB, 14, { trashedAt: ago(11) }),
];
