## General Guidelines

- No fallback mechanisms — they hide real failures. Instead of a fallback branch in a condition, use assertions or throw and error please!
- Avoid race conditions at all costs. Espcially infinite loops.
- Always seperate UI rendering from data handling. Data and logic should be provided to a UI component, not computed inside the component.
- Avoid private functions and fields.
- Avoid debug logging.
- Always use Conventional Commits syntax for commit messages, examples: `feat: Added blend modes` or `fix: Crop not working`
- You are NOT allowed in install arbitrary npm packages!!!
- ALWAYS mark backwards compatible code paths or depricated functions as deprecated, for example with a @depricated comment.
- Do NOT include backwards compatibility comments or code for code that has not been committed yet!!!
- Less code is better than more code. Before implementing a "fix" or adding a new feature, ALWAYS look for a reason not to write new code. It may already exist in a similar form in the codebase.
- NEVER just run tests and checks after doing something, I tell you when we are done and should check the code.
- NEVER write yourself as co-author in commits
- NEVER read `.env` files, credentials, or vaults directly. Ask me for the values you need instead.

### Tests

- Do not write unit-tests. Tests should be on an integration level. Testing individual units is not useful for most cases, since it will never catch errors in a combination of units.
- You should prefere writing integration and property tests. For example, testing a cli should consist of a bash script actually using the cli and expecting a certain output. Or taking a snapshot of visual output, to compare to. etc.

### Design

- Before implementing a design, think of who and what someone is going to use the interface for. Consider their persepctive for optimal results.
- We like beautiful designs, things should be beautiful.

For worker sub-agents, please prefere to use deepseek-v4.1-flash-fast with opencode if possible. 