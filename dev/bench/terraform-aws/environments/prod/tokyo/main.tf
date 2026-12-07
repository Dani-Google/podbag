module "network" {
  source     = "../../../modules/regional-network"
  name       = "podbag-mirror-prod-tokyo"
  cidr_block = "10.30.0.0/16"
}
