# Fill a template

**The job:** a template (invoice, quote, contract schedule, report cover) has fields to
fill in. You want to fill it from data (a form, a database row, a JSON file) without
touching its layout, formulas, print settings or logo.

**Sample:** `invoice-template.xlsx` and `invoice-1042.json`
([get the samples](README.md#get-the-sample-files)). The template's fields are named
cells (`CustomerName`, `InvoiceNo`, `InvoiceDate`, `CustomerAddress`, `TaxRate`) and an
Excel table `Lines` for the invoice lines. Names make templates robust: the fill keeps
working if someone moves a field.

## Ask your agent

> Fill ~/xle-samples/invoice-template.xlsx for Northwind Traders, 12 Harbour Road,
> Bristol: invoice INV-1042 dated 30 November 2026, 4 desk lamps at 29, 2 monitor arms at
> 79 and 3 hours of installation at 45. Save it as invoice-1042.xlsx and tell me the total.

The agent finds the named fields with `xlsx_open`, fills them with `xlsx_fill_template`,
checks the result and saves.

## With the command line

**1. List the fields.** The summary shows the names and the table:

```sh
xle summary invoice-template.xlsx
```
<!-- expect: table Lines A8:D13 (5 data rows): Description | Qty | Unit price | Amount -->
<!-- expect: CustomerName=Invoice!$A$4 -->

**2. Look at the values file.** Keys are names, cells (`Invoice!E2`) or table columns
(`Lines[Qty]`, filled top-down from the first row). Dates are written `{"date": "…"}` so
they become real Excel dates:

```sh
cat invoice-1042.json
```
<!-- expect: "Lines[Qty]": [4, 2, 3], -->

```json
{
  "InvoiceNo": "INV-1042",
  "InvoiceDate": {"date": "2026-11-30"},
  "CustomerName": "Northwind Traders",
  "CustomerAddress": "12 Harbour Road, Bristol",
  "Lines[Description]": ["Desk lamp", "Monitor arm", "Installation (hours)"],
  "Lines[Qty]": [4, 2, 3],
  "Lines[Unit price]": [29, 79, 45]
}
```

**3. Fill it:**

```sh
xle fill invoice-template.xlsx -o invoice-1042.xlsx --values @invoice-1042.json
```
<!-- expect: Invoice!A4 (via CustomerName): (empty) → "Northwind Traders" -->
<!-- expect: Invoice!B10 (via Lines[Qty]): (empty) → 2 -->
<!-- expect: Nothing else changed. -->

Each line of the report says which field filled which cell. The amounts, subtotal, tax
and total are formulas in the template; xle computes them and stores the results.

**4. Check the totals and the due date** (the template computes it as date + 30):

```sh
xle read invoice-1042.xlsx 'Invoice!C15:D18'
xle read invoice-1042.xlsx 'Invoice!D2:E4'
```
<!-- expect: | 18 | Total due | 490.8 | -->
<!-- expect: | 4 | Due | 2026-12-30 | -->

A few fields can go straight on the command line instead of a file:

```sh
xle fill invoice-template.xlsx -o quick.xlsx CustomerName='Contoso Ltd' InvoiceNo=INV-1043 TaxRate=0.1
```
<!-- expect: Invoice!D16 (via TaxRate): 0.2 → 0.1 -->

## Many documents at once

One file per row of data is a loop. For example, from a folder of JSON files:

```sh
mkdir -p invoices
for f in invoice-*.json; do
  xle fill invoice-template.xlsx -o "invoices/${f%.json}.xlsx" --values "@$f" > /dev/null
done
ls invoices
```
<!-- expect: invoice-1042.xlsx -->

## What to look for

- A key that matches nothing is an error, and nothing is written: `xle` never fills "most"
  of a template.
- More values than table rows is refused too (the table is not resized). Make the table
  long enough in the template, or insert rows first with `xle insert-rows`.
- Text that starts with `=` would become a formula: write `{"text": "=not a formula"}`, or
  start it with an apostrophe.
