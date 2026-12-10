// Seeded fixture shared by both libraries: 1 % projects, 9 % groups, 90 % leaf tasks (3 levels),
// leaves and groups chained finish-to-start, plus one link from each group's last leaf to the next
// group's first leaf. Dates are whole days since 1970-01-01, end exclusive.

export interface FixtureTask {
  id: number;
  parent: number;
  level: 0 | 1 | 2;
  text: string;
  start: number;
  end: number;
}

export interface FixtureLink {
  id: number;
  source: number;
  target: number;
}

export interface Fixture {
  tasks: FixtureTask[];
  links: FixtureLink[];
}

// Monday 2027-01-04.
export const FIRST_DAY = Date.UTC(2027, 0, 4) / 86_400_000;

export function dayToDate(day: number): Date {
  return new Date(1970, 0, 1 + day);
}

export function dateToDay(date: Date): number {
  return Math.round(Date.UTC(date.getFullYear(), date.getMonth(), date.getDate()) / 86_400_000);
}

function mulberry32(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4_294_967_296;
  };
}

export function makeFixture(count: number, seed = 1): Fixture {
  if (count % 100 !== 0) throw new Error(`fixture size must be a multiple of 100, got ${count}`);
  const random = mulberry32(seed);
  const tasks: FixtureTask[] = [];
  const links: FixtureLink[] = [];
  let nextId = 1;
  let nextLinkId = 1_000_000;
  const link = (source: number, target: number) => links.push({ id: nextLinkId++, source, target });

  for (let p = 0; p < count / 100; p++) {
    const project: FixtureTask = { id: nextId++, parent: 0, level: 0, text: `Project ${p + 1}`, start: FIRST_DAY, end: FIRST_DAY };
    tasks.push(project);
    let groupStart = FIRST_DAY;
    let previousGroup: FixtureTask | null = null;
    let previousLeaf: FixtureTask | null = null;
    for (let g = 0; g < 9; g++) {
      const group: FixtureTask = { id: nextId++, parent: project.id, level: 1, text: `Group ${p + 1}.${g + 1}`, start: groupStart, end: groupStart };
      tasks.push(group);
      if (previousGroup) link(previousGroup.id, group.id);
      let day = groupStart;
      for (let l = 0; l < 10; l++) {
        const start = day + (l === 0 ? 0 : Math.floor(random() * 2));
        const end = start + 1 + Math.floor(random() * 5);
        const leaf: FixtureTask = { id: nextId++, parent: group.id, level: 2, text: `Task ${p + 1}.${g + 1}.${l + 1}`, start, end };
        tasks.push(leaf);
        if (previousLeaf) link(previousLeaf.id, leaf.id);
        previousLeaf = leaf;
        day = end;
      }
      group.end = day;
      groupStart = day;
      previousGroup = group;
    }
    project.end = groupStart;
  }
  return { tasks, links };
}
