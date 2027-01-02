/**
 * A story's `beforeEach` that sets the clock to `start`, from where it runs on. For a story that
 * checks a date as it is read today: the year is written only when it is not the current one.
 */
export function clockFrom(start: string): () => () => void {
	return () => {
		const RealDate = globalThis.Date;
		const behind = RealDate.now() - RealDate.parse(start);
		globalThis.Date = new Proxy(RealDate, {
			construct: (target, args: unknown[], self) =>
				Reflect.construct(target, args.length > 0 ? args : [target.now() - behind], self) as Date,
			get: (target, key) =>
				key === 'now' ? () => target.now() - behind : (Reflect.get(target, key) as unknown)
		});
		return () => {
			globalThis.Date = RealDate;
		};
	};
}
