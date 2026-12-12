import { describe, expect, it } from "bun:test";
import { renderToStaticMarkup } from "react-dom/server";

import { BankPickerField } from "./bank-card-dialog";
import {
  MAX_SHAREABLE_CONTACTS,
  buildContactCardSendPayloads,
  filterShareableContacts,
  toggleSelectedContactId,
} from "./contact-card-dialog";
import { RichCardMedia, isGenericZaloProfileUrl } from "./rich-card";

describe("RichCardMedia contact and bank cards", () => {
  it("treats generic zalo.me and zaloapp.com landing URLs as non-profile links", () => {
    expect(isGenericZaloProfileUrl("https://zalo.me/")).toBe(true);
    expect(isGenericZaloProfileUrl("https://zalo.me/vi/")).toBe(true);
    expect(isGenericZaloProfileUrl("https://www.zaloapp.com")).toBe(true);
    expect(isGenericZaloProfileUrl("https://zalo.me/0943174811")).toBe(false);
  });

  it("renders contact card with in-app profile action instead of opening generic zalo.me/vi", () => {
    const html = renderToStaticMarkup(
      <RichCardMedia
        card={{
          kind: "contact_card",
          user_id: "123456789",
          display_name: "Ngọc Dev",
          avatar: null,
          phone: "+84943174811",
          qr_code_url: "https://qr.example/123.png",
          href: "https://zalo.me/vi/",
        }}
      />,
    );
    expect(html).toContain("Mở hồ sơ");
    expect(html).toContain('data-profile-mode="in-app"');
  });

  it("renders BankCardView with VietQR image", () => {
    const html = renderToStaticMarkup(
      <RichCardMedia
        card={{
          kind: "bank_card",
          account_id: "acc-1",
          id: "card-1",
          bank_logo: null,
          bank_name: "ACB",
          bank_number: "12345678",
          bin: "970416",
          holder_name: "NGUYEN VAN A",
          is_default: true,
          is_public: true,
        }}
      />,
    );
    expect(html).toContain("https://img.vietqr.io/image/970416-12345678-compact2.svg");
  });
});

describe("BankPickerField dropdown collapse behavior", () => {
  const noop = () => undefined;

  it("does not render bank dropdown options when closed", () => {
    const html = renderToStaticMarkup(
      <BankPickerField
        open={false}
        onOpenChange={noop}
        query=""
        onQueryChange={noop}
        selectedBank={{ shortName: "ACB", fullName: "Ngân hàng TMCP Á Châu", bin: "970416" }}
        onSelectBank={noop}
      />,
    );
    expect(html).not.toContain("Ngân hàng TMCP An Bình");
    expect(html).toContain("ACB");
  });

  it("renders bank dropdown options when open", () => {
    const html = renderToStaticMarkup(
      <BankPickerField
        open={true}
        onOpenChange={noop}
        query=""
        onQueryChange={noop}
        selectedBank={null}
        onSelectBank={noop}
      />,
    );
    expect(html).toContain("Ngân hàng TMCP An Bình");
  });
});

describe("filterShareableContacts", () => {
  it("excludes groups and cloud threads and matches Vietnamese diacritic-folded names", () => {
    const sample = [
      { id: "u1", name: "Ngọc Dev", is_group: false, presentation: { hidden: false } },
      { id: "g1", name: "Nhóm Dev", is_group: true, presentation: { hidden: false } },
      { id: "cloud", name: "Cloud của tôi", is_group: false, presentation: { hidden: false } },
      { id: "u2", name: "Anh Huy", is_group: false, presentation: { hidden: false } },
      { id: "u3", name: "Ẩn", is_group: false, presentation: { hidden: true } },
    ] as unknown as Parameters<typeof filterShareableContacts>[0];

    expect(filterShareableContacts(sample, "").map((t) => t.id)).toEqual(["u2", "u1"]);
    expect(filterShareableContacts(sample, "ngoc").map((t) => t.id)).toEqual(["u1"]);
  });

  it("supports multi-select toggling up to MAX_SHAREABLE_CONTACTS and builds payloads", () => {
    let selected: string[] = [];
    for (let i = 1; i <= MAX_SHAREABLE_CONTACTS; i += 1) {
      const res = toggleSelectedContactId(selected, `u-${i}`);
      expect(res.limitReached).toBe(false);
      selected = res.next;
    }
    expect(selected).toHaveLength(MAX_SHAREABLE_CONTACTS);

    const overLimit = toggleSelectedContactId(selected, "u-10");
    expect(overLimit.limitReached).toBe(true);
    expect(overLimit.next).toHaveLength(MAX_SHAREABLE_CONTACTS);

    const deselected = toggleSelectedContactId(selected, "u-1");
    expect(deselected.limitReached).toBe(false);
    expect(deselected.next).toHaveLength(MAX_SHAREABLE_CONTACTS - 1);

    const sampleThreads = [
      { id: "u-1", name: "Anh Huy", phone: "0964362980", is_group: false },
      { id: "u-2", name: "Ngọc Dev", is_group: false },
    ] as unknown as Parameters<typeof buildContactCardSendPayloads>[0];

    const withPhone = buildContactCardSendPayloads(sampleThreads, true);
    expect(withPhone).toHaveLength(2);
    expect(withPhone[0]?.user_id).toBe("u-1");
    expect(withPhone[0]?.phone).toBe("0964362980");
    expect(withPhone[1]?.display_name).toBe("Ngọc Dev");
    expect(withPhone[1]?.phone).toBeNull();

    const withoutPhone = buildContactCardSendPayloads(sampleThreads, false);
    expect(withoutPhone[0]?.phone).toBeNull();
  });
});
