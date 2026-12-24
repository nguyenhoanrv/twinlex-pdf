// Imported first by main.ts, for its effects: the environment has to be clean before any pi-ai module reads it while loading.
import { cleanEnvironment } from "./environment.ts";

cleanEnvironment(process.env);
