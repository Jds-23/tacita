import { SwapForm } from "../Forms";
import { FormPage } from "./FormPage";
import type { PageProps } from "./page";

export const Swap = (props: PageProps) => <FormPage {...props} kind="swap" Form={SwapForm} />;
