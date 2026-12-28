import type { RichCardPayload } from "@/shared/types/ipc.generated";
import {
  BankCardView,
  ECardView,
  InfoChatView,
  OaCardListView,
} from "./rich-card/content-and-bank-cards";
import { isGenericZaloProfileUrl } from "./rich-card/helpers";
import { ContactCardView, LocationCardView } from "./rich-card/location-and-contact-cards";

export { isGenericZaloProfileUrl };

interface RichCardMediaProps {
  card: RichCardPayload;
  flush?: boolean;
  onNotify?: (message: string) => void;
}

export function RichCardMedia({ card, flush = false, onNotify }: RichCardMediaProps) {
  switch (card.kind) {
    case "location":
      return <LocationCardView card={card} flush={flush} />;
    case "contact_card":
      return <ContactCardView card={card} flush={flush} onNotify={onNotify} />;
    case "e_card":
      return <ECardView card={card} flush={flush} onNotify={onNotify} />;
    case "info_chat":
      return <InfoChatView card={card} flush={flush} onNotify={onNotify} />;
    case "oa":
      return <OaCardListView card={card} flush={flush} onNotify={onNotify} />;
    case "bank_card":
      return <BankCardView card={card} flush={flush} onNotify={onNotify} />;
  }
}
