CREATE TABLE customers (id BIGINT PRIMARY KEY);
CREATE TABLE orders (customer_id BIGINT NOT NULL REFERENCES customers);
CREATE TABLE invoices (customer_id BIGINT NOT NULL REFERENCES customers);
