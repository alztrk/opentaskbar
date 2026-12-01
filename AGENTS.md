# Agent Guidelines

## File Organization

- **NEVER** create temporary files in the project root directory
- Use appropriate subdirectories:
  - `tmp/` or `.tmp/` for temporary files
  - `build/` or `dist/` for build outputs
  - `.cache/` for cache files
  - `logs/` for log files

## Code Quality

- Follow existing code style and conventions in the codebase
- Use existing libraries and utilities rather than reinventing
- Write tests for new functionality
- Run lint/typecheck before considering work complete

## General

- Read existing files before editing
- Make minimal, focused changes
- Don't leave debug/console.log statements in production code