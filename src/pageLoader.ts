// Fetches the pages of one result list that the visible rows need, one
// request at a time, so a scrollbar drag fetches where it stopped rather than
// every page it passed over.

export class PageLoader<T> {
  private first = 0;
  private last = -1;
  private readonly loaded = new Set<number>();
  private busy = false;
  private disposed = false;

  /**
   * `fetchPage` gets page `n` (rows `n * pageSize` onwards); `onPage` takes
   * each page that arrives, `onError` each request that fails.
   */
  constructor(
    private readonly pageSize: number,
    private readonly fetchPage: (page: number) => Promise<T>,
    private readonly onPage: (page: number, result: T) => void,
    private readonly onError: (e: unknown) => void,
  ) {}

  /** Rows `first..=last` are on screen now. */
  show(first: number, last: number): void {
    this.first = first;
    this.last = last;
    this.next();
  }

  /** Stops for good: an answer still on its way is dropped, and nothing more is fetched. */
  dispose(): void {
    this.disposed = true;
  }

  /** Fetches the first missing page of the rows on screen, unless a request is out. */
  private next(): void {
    if (this.busy || this.disposed) return;
    const page = this.missing();
    if (page === undefined) return;
    this.busy = true;
    this.fetchPage(page).then(
      (result) => {
        this.busy = false;
        if (this.disposed) return;
        this.loaded.add(page);
        this.onPage(page, result);
        this.next();
      },
      (e) => {
        this.busy = false;
        if (this.disposed) return;
        this.onError(e);
      },
    );
  }

  private missing(): number | undefined {
    for (let page = Math.floor(this.first / this.pageSize); page <= Math.floor(this.last / this.pageSize); page++) {
      if (!this.loaded.has(page)) return page;
    }
    return undefined;
  }
}
