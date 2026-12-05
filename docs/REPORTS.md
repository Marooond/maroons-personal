# Report export formats

## CSV schema

One "tidy" table so every report shares the same columns. UTF-8 with BOM, CRLF line endings, RFC 4180 quoting. Text cells that start with
`=`, `+`, `-` or `@` are prefixed with `'` so spreadsheets never evaluate them as formulas.

| Column | Meaning |
|---|---|
| `section` | Block title (`report`, `Summary`, `Drives`, `Utilisation`, `note`, …) |
| `item` | Row label: a key, `row N` for tables, or the series name for charts |
| `timestamp` | ISO 8601 local time with offset for time-series points (empty otherwise) |
| `label` | Column name for table cells (empty otherwise) |
| `value` | The value (numbers use `.` as decimal separator) |
| `unit` | Unit for chart points (`%`, `°C`, ` KB/s`), empty otherwise |

The first rows describe the report: `report,title`, `report,machine` (`[redacted]` when hidden), `report,range`.

Chart values are the **average** of each interval: 5 s for ranges up to 6 h, 1 min up to 14 days, 1 h beyond. Only time while the app was running is covered.

## PDF

A4, Helvetica, a header with title, machine name (or `[redacted]`), generation time and range; tables continue across pages; charts are vector
line paths with legends (lines break where no data was recorded), so they are sharp at any zoom or DPI.

## Scheduled reports

The automation action "Generate a report (PDF)" writes the last 7 days to `Documents\Maroon's Personal Reports\<kind>-<date>.pdf`.
