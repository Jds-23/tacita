import { SendForm } from "../Forms";
import { FormPage } from "./FormPage";
import type { PageProps } from "./page";

export const Send = (props: PageProps) => <FormPage {...props} kind="transfer" Form={SendForm} />;
