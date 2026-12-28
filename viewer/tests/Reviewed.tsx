// A shared run an agent said something of, before and after its fix (review.json: `sonde review --since`'s, as kept).

import { mount } from "nsh";
import { type SharedRun, RunViewer } from "../RunViewer";
import sample from "../sample.json";
import review from "./review.json";

mount(() => <RunViewer data={{ ...sample, review } as unknown as SharedRun} />);
