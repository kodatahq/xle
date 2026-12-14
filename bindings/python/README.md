# xle (Python)

Lossless round-trip XLSX editing with a Rust core. Includes the `xle` command line
for agents (`xle summary|read|set|fill|diff`). See the repository README.

```python
import xle, json
data = open("report.xlsx", "rb").read()
result, text, _ = xle.agent_call("summary", [data])
print(text)
result, text, new = xle.agent_call("set", [data], json.dumps({"edits": [{"cell": "Summary!B2", "value": 42}]}))
open("report.out.xlsx", "wb").write(new)
```

The MCP server for agents ships on npm: `npx -y xle mcp` (see the repository README).

<!-- MCP Registry ownership marker: mcp-name: io.github.kodatahq/xle -->
