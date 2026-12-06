import { describe, expect, test } from "vitest";
import { PageLoader } from "./pageLoader";

/** A fake backend whose requests answer only when the test says so. */
function fakeBackend() {
  const requests: { page: number; resolve(items: string): void; reject(e: unknown): void }[] = [];
  const loaded: [number, string][] = [];
  const errors: unknown[] = [];
  const loader = new PageLoader<string>(
    10,
    (page) => new Promise((resolve, reject) => requests.push({ page, resolve, reject })),
    (page, items) => loaded.push([page, items]),
    (e) => errors.push(e),
  );
  /** Answers the oldest open request, and lets the loader react. */
  async function answer() {
    const request = requests.shift();
    if (request === undefined) throw new Error("no request open");
    request.resolve(`page ${request.page}`);
    await settle();
  }
  return { loader, requests, loaded, errors, answer };
}

/** Lets resolved promises run their callbacks. */
const settle = () => new Promise((resolve) => setTimeout(resolve));

const pages = (requests: { page: number }[]) => requests.map((r) => r.page);

describe("PageLoader", () => {
  test("fetches the pages of the visible rows one at a time", async () => {
    const { loader, requests, loaded, answer } = fakeBackend();
    loader.show(5, 25);
    expect(pages(requests)).toEqual([0]);
    await answer();
    expect(pages(requests)).toEqual([1]);
    await answer();
    await answer();
    expect(requests).toEqual([]);
    expect(loaded).toEqual([
      [0, "page 0"],
      [1, "page 1"],
      [2, "page 2"],
    ]);
  });

  test("a drag fetches where it stopped, not the pages it passed over", async () => {
    const { loader, requests, loaded, answer } = fakeBackend();
    loader.show(0, 9);
    for (let row = 100; row <= 500; row += 100) loader.show(row, row + 9);
    expect(pages(requests), "one request out at a time").toEqual([0]);
    await answer();
    expect(pages(requests)).toEqual([50]);
    await answer();
    expect(requests).toEqual([]);
    expect(loaded.map(([page]) => page)).toEqual([0, 50]);
  });

  test("never fetches a page twice", async () => {
    const { loader, requests, answer } = fakeBackend();
    loader.show(0, 15);
    await answer();
    await answer();
    loader.show(20, 29);
    await answer();
    loader.show(0, 29);
    expect(requests).toEqual([]);
  });

  test("once disposed, drops the answer it waits for and fetches nothing more", async () => {
    const { loader, requests, loaded, answer } = fakeBackend();
    loader.show(0, 25);
    loader.dispose();
    await answer();
    expect(loaded).toEqual([]);
    expect(requests).toEqual([]);
    loader.show(30, 39);
    expect(requests).toEqual([]);
  });

  test("reports a failed page and tries it again only when shown again", async () => {
    const { loader, requests, errors, loaded, answer } = fakeBackend();
    loader.show(0, 9);
    requests.shift()!.reject("locked");
    await settle();
    expect(errors).toEqual(["locked"]);
    expect(requests, "no retry loop").toEqual([]);
    loader.show(0, 9);
    await answer();
    expect(loaded).toEqual([[0, "page 0"]]);
  });
});
