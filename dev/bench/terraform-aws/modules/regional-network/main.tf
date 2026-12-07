variable "cidr_block" { type = string }
variable "name" { type = string }

resource "aws_vpc" "this" {
  cidr_block = var.cidr_block
  tags       = { Name = var.name }
}

# Terraform removes the default allow-all egress rule on creation.
resource "aws_security_group" "app" {
  name        = "${var.name}-app"
  description = "Reserved for the Terraform provider mirror example"
  vpc_id      = aws_vpc.this.id
  tags        = { Name = "${var.name}-app" }
}
