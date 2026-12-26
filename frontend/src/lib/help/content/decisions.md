## Where to find it

Open **Settings** in the left navigation, then **Steering**. The **Decisions** section at the top holds the master switch and the limits. The **Decision points** section below it lists every decision point and how often its answers were right, week by week. For a single session, open the session, open **Session controls**, then **Steering activity**, and open the **Intervention timeline**. For a fleet seat, open the fleet, click the seat, and read the **Decisions** group in the inspector.

## What a decision point is

At a number of places mike has to answer a small question before it acts: is this nudge worth sending, does this message correct the previous turn, does this mail need to wake the seat now. A decision point is one of those places. At each one a small model, the decision model, answers a narrow, typed question, and mike's own code decides what to do with the answer. The decision model never writes the nudge or takes the action itself.

Every call is recorded, with the question, the answer, how long it took and what it cost. When the call fails, times out or is refused, mike acts as it would with decisions off. A failed call never blocks a session.

## The switch

The **Decisions** switch in the Decisions section turns the whole layer on or off. It applies to the next decision with no restart. With the switch off, no decision point calls the decision model, whatever its own mode says.

The setting **Points Jev answers** says which model answers a point: mike's own model, which needs no key, or Jev, an outside model on OpenRouter. When Jev answers every point, the layer is also off without an OpenRouter key. Where mike shows **off: no OpenRouter key**, add a key under **Settings**, then **Integrations**. Where it shows **off: the decisions toggle is off**, turn the switch on. The two reasons look alike in the lists but are fixed in different places.

## Modes

Each decision point has its own mode.

- **On**: the answer is acted on.
- **Shadow**: the answer is recorded and compared with what happened, but mike does not act on it. Use it to watch a new point before trusting it.
- **Off**: the point does not call the decision model.

To change a mode, click the point's row in the Decision points table and use the **Mode** selector. A point that is on shows no mode in its row; the others show **off** or **shadow** after the name. The five fleet points are the exception. Their mode comes from the fleet's definition, so the opened row shows **set per fleet** instead of a selector.

## Reading the Decision points table

Each row is one decision point and each column is one of the last eight weeks, starting on the Monday it names. A cell shows how often the point was right that week, counting only labels that Jev did not write.

- With 10 labels or more, the cell shows the share that was right and then the number of labels. From 30 labels on, the bar under it is coloured.
- With fewer than 10 labels it shows the number right out of the total, such as **3/4**.
- An empty bar means there were calls that week and no labels.
- A blank cell means there were no calls. A row that reads **no calls** had none in all eight weeks.

**1 finding** after a name is a problem the periodic review found. When more than one model has answered at a point, each has its own line, with its name.

Click a row to open it. It shows each week's calls, the median time of a call and who wrote the labels. Below that are the figures for the last 14 days: **Applied** counts the answers that changed what mike did, **Failed** counts the calls without a usable answer, and **Spend** is what the calls cost. The findings follow, written out.

Points that mike no longer asks are in the last group, **No longer asked**, which is closed until you click it. When the layer is off but earlier calls exist, the table stays visible under a **Decisions off** note so the history can still be read.

## Whether a nudge was right

When a steerer's nudge was later labelled, its row in the intervention timeline says **sent right** or **sent wrong**.
