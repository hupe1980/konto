// Who may do what in kontod. Everything not permitted here is denied.

// Tenants do not read each other: no caller reaches another creditor's data.
@id("tenant")
forbid (principal, action, resource)
unless { resource.creditor == principal.creditor };

// A clerk: everything for its creditor. Its own pages only when a person signed in.
@id("clerk")
permit (principal, action, resource)
when { principal.role == "clerk" }
unless { action == Konto::Action::"me.use" };

// A signed-in person, customer or staff, reads and changes their own access.
@id("signed-in")
permit (principal, action == Konto::Action::"me.use", resource)
when { principal.signed };

// A producer delivers charges, sections and erasure confirmations, previews a bill
// request, pulls its own engine's orders and reads its own engine's site bindings. It
// registers the payment references of its own contracts and follows their payments: kontod
// checks the contract, which names its engine.
@id("producer")
permit (
  principal,
  action in [Konto::Action::"charge.deliver", Konto::Action::"payment.earmark"],
  resource
)
when { principal.role == "producer" };

@id("producer-orders")
permit (
  principal,
  action in [Konto::Action::"order.pull", Konto::Action::"site.read"],
  resource is Konto::Engine
)
when { principal.role == "producer" && principal.engine != "" && resource.name == principal.engine };

// A producer reads its own engine's events.
@id("producer-feed")
permit (principal, action == Konto::Action::"feed.read", resource is Konto::Feed)
when { principal.role == "producer" && principal.engine != "" && resource.engine == principal.engine };

// The operator's subscriber reads the operator's events; nothing else.
@id("subscriber")
permit (principal, action == Konto::Action::"feed.read", resource is Konto::Feed)
when { principal.role == "subscriber" && resource.engine == "" };

// The operator's adapter binds sites to accounts and reads the bindings; nothing else.
@id("adapter")
permit (
  principal,
  action in [Konto::Action::"site.bind", Konto::Action::"site.read"],
  resource
)
when { principal.role == "adapter" };

// The operator's accounting integration hands the books to the general ledger; nothing else.
@id("accounting")
permit (principal, action == Konto::Action::"books.handover", resource is Konto::Creditor)
when { principal.role == "accounting" };

// The operator's bank channel takes confirmed runs to the bank and delivers the bank's files;
// nothing else. Only a clerk puts a run back in the outbox: kontod checks the role.
@id("bank")
permit (principal, action == Konto::Action::"bank.transmit", resource is Konto::Creditor)
when { principal.role == "bank" };

// A courier sends sealed bills.
@id("courier")
permit (
  principal,
  action in [Konto::Action::"delivery.send", Konto::Action::"document.read"],
  resource
)
when { principal.role == "courier" };

// The operator's customer site reads accounts and bills; it never writes.
@id("portal")
permit (
  principal,
  action in [Konto::Action::"accounts.read", Konto::Action::"document.read", Konto::Action::"account.read"],
  resource
)
when { principal.role == "portal" };

// A signed-in customer: their own accounts only, and settings only as the holder.
@id("customer")
permit (
  principal,
  action in [
    Konto::Action::"accounts.read",
    Konto::Action::"document.read",
    Konto::Action::"settings.use"
  ],
  resource
)
when { principal.role == "customer" };

@id("customer-account")
permit (principal, action == Konto::Action::"account.read", resource is Konto::Account)
when { principal.role == "customer" && principal.accounts.contains(resource.id) };

@id("customer-holder")
permit (principal, action == Konto::Action::"account.manage", resource is Konto::Account)
when { principal.role == "customer" && principal.holds.contains(resource.id) };
