### Fixed

- The CGI program runs the conversion in a child process with a memory limit. A conversion above the limit gets HTTP 413 with a named error. When the child process fails, the CGI program writes the cause to the log of the web server.
